const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);
const make = (tag, props = {}, ...children) => {
  const element = Object.assign(document.createElement(tag), props);
  element.append(...children);
  return element;
};

/// Runs `action`, showing what went wrong in `where`.
async function attempt(where, action) {
  where.textContent = "";
  try {
    return await action();
  } catch (error) {
    where.textContent = String(error);
  }
}

const LANGUAGES = [["en", "English"], ["de", "German"], ["es", "Spanish"], ["it", "Italian"], ["ru", "Russian"]];

async function row(voice) {
  const error = make("p", { className: "error", role: "alert" });
  // Each control says whose it is, for screen readers.
  const of = (what) => `${what}: ${voice.name}`;
  /** True when it worked. */
  const change = (command, args) =>
    attempt(error, async () => {
      await invoke(command, { id: voice.id, ...args });
      return true;
    });

  const on = make("input", { type: "checkbox", checked: voice.enabled, title: "Offer to programs", ariaLabel: of("Offer to programs") });
  on.onchange = () => change("set_enabled", { enabled: on.checked });

  const name = make("input", { type: "text", value: voice.name, dir: "auto", maxLength: 60, ariaLabel: of("Name") });
  name.onchange = () => change("rename", { name: name.value });

  const shown = make("span", { className: "speed", textContent: voice.speed.toFixed(2) });
  const speed = make("input", { type: "range", min: 0.5, max: 2, step: 0.05, value: voice.speed, ariaLabel: of("Speed") });
  speed.oninput = () => (shown.textContent = Number(speed.value).toFixed(2));
  speed.onchange = () => change("set_speed", { speed: Number(speed.value) });

  const latin = make("select", { title: "Language of text in Latin letters", ariaLabel: of("Language of Latin text") },
    ...LANGUAGES.map(([value, textContent]) => make("option", { value, textContent })));
  latin.value = voice.latin_lang;
  latin.onchange = () => change("set_latin", { lang: latin.value });

  const play = make("button", { textContent: "Preview", ariaLabel: of("Preview") });
  play.onclick = async () => {
    play.disabled = true;
    await change("preview_voice");
    play.disabled = false;
  };

  const item = make("li", {}, on, name, speed, shown, latin, play);
  if (!(await invoke("built_in", { id: voice.id }))) {
    const remove = make("button", { textContent: "Delete", ariaLabel: of("Delete") });
    // Two clicks: the page has no dialog of its own to ask with.
    remove.onclick = async () => {
      if (remove.textContent === "Delete") {
        remove.textContent = "Really delete?";
        remove.ariaLabel = of("Really delete?");
        setTimeout(() => {
          remove.textContent = "Delete";
          remove.ariaLabel = of("Delete");
        }, 4000);
        return;
      }
      // Redrawing after a failure would wipe the reason.
      if (await change("delete")) await list();
    };
    item.append(remove);
  }
  item.append(error);
  return item;
}

async function list() {
  await attempt($("voices-error"), async () => {
    $("notice").textContent = (await invoke("notice")) ?? "";
    const voices = await invoke("voices");
    $("list").replaceChildren(...(await Promise.all(voices.map(row))));
  });
}

for (const tab of document.querySelectorAll("nav button")) {
  tab.onclick = () => {
    for (const other of document.querySelectorAll("nav button")) {
      other.classList.toggle("on", other === tab);
      $(other.dataset.tab).hidden = other !== tab;
    }
    invoke("stop_preview");
    cancelTake();
    if (tab.dataset.tab === "voices") list();
  };
}

let recording = null;
let made = null;

// While a voice is being made of a recording, no other can be taken.
let making = false;
function busy(on) {
  making = on;
  $("record").disabled = $("open-recorder").disabled = $("pick").disabled = on;
}

$("pick").onclick = async () => {
  cancelTake();
  const path = await invoke("pick_recording");
  if (!path) return;
  $("recorder").hidden = true;
  invoke("drop_take");
  recording = path;
  $("picked").textContent = path.split("\\").pop();
  $("make").disabled = false;
  if (!$("new-name").value) $("new-name").value = $("picked").textContent.replace(/\.[^.]*$/, "").slice(0, 60);
};

$("make").onclick = async () => {
  cancelTake();
  busy(true);
  $("make").disabled = true;
  $("make").textContent = "Making the voice…";
  const gender = document.querySelector('input[name="gender"]:checked').value;
  const voice = await attempt($("add-error"), () =>
    invoke("add_voice", { recording, name: $("new-name").value, gender }));
  $("make").textContent = "Make the voice";
  busy(false);
  $("make").disabled = !recording;
  if (!voice) return;
  made = voice;
  $("made-name").textContent = `${voice.name} is ready.`;
  $("made").hidden = false;
  $("make").disabled = true;
  // The take is gone once the voice is made of it.
  $("hear").hidden = true;
};

const done = () => {
  cancelTake();
  invoke("stop_preview");
  invoke("drop_take");
  made = recording = null;
  $("made").hidden = true;
  $("picked").textContent = $("new-name").value = "";
  $("make").disabled = true;
  $("recorder").hidden = true;
};

$("listen").onclick = async () => {
  $("listen").disabled = true;
  await attempt($("add-error"), () => invoke("preview_voice", { id: made.id }));
  $("listen").disabled = false;
};
$("keep").onclick = done;
$("discard").onclick = async () => {
  cancelTake();
  await attempt($("add-error"), () => invoke("delete", { id: made.id }));
  done();
};

let taking = null;
// Counts the takes given up, so one that starts late is stopped at once.
let takes = 0;

function cancelTake() {
  takes++;
  taking?.cancel();
  taking = null;
  $("record").textContent = "Record";
  $("record").disabled = making;
  waiting(false);
  $("level").value = 0;
  $("timer").textContent = "";
  $("record-status").textContent = "";
}

// "Wait…" stands where the level bar is until the microphone has settled.
function waiting(on) {
  $("wait").hidden = !on;
  $("level").hidden = on;
}

// A button loses the focus while it is off; Space must still press Stop.
function ready(text) {
  const button = $("record");
  button.textContent = text;
  button.disabled = false;
  if (document.activeElement === document.body) button.focus();
}

function script() {
  // So a screen reader reads it in its own language.
  $("script").lang = $("script-language").value;
  const sentences = TEXTS[$("script-language").value][1][$("script-number").value];
  const length = Number($("script-length").value);
  // A few words stand alone; the sentences start afresh.
  $("script").textContent = sentences.slice(length > 1 ? 1 : 0, length).join(" ");
}
$("script-language").append(...Object.entries(TEXTS).map(([value, [textContent]]) =>
  make("option", { value, textContent, lang: value })));
$("script-language").onchange = $("script-number").onchange = $("script-length").onchange = script;
script();

$("open-recorder").onclick = () => {
  $("recorder").hidden = false;
  $("hear").hidden = true;
};

async function keep(samples) {
  cancelTake();
  const mine = takes;
  // Record stays off until the take is saved, or the two would cross.
  $("record").disabled = true;
  $("record-status").textContent =
    samples.length >= LONGEST ? "Stopped: that is enough." : "Recording stopped.";
  const take = await attempt($("record-error"), () => invoke("save_take", new Uint8Array(samples.buffer)));
  // Given up meanwhile.
  if (mine !== takes) return invoke("drop_take");
  ready(take ? "Record again" : "Record");
  if (!take) return;
  recording = take.path;
  const better = take.seconds < 6 ? ". 6 seconds or more sounds much more like you." : "";
  $("picked").textContent = `Your recording, ${take.seconds.toFixed(1)} s${better}`;
  $("make").disabled = false;
  $("hear").hidden = false;
}

$("record").onclick = async (event) => {
  // The second half of a double click is not a new wish.
  if (event.detail > 1) return;
  if (taking) return taking.stop();
  invoke("stop_preview");
  $("record-error").textContent = "";
  $("hear").hidden = true;
  $("make").disabled = true;
  $("record").disabled = true;
  recording = null;
  $("picked").textContent = "";
  const mine = ++takes;
  waiting(true);
  $("record-status").textContent = "Wait.";
  let loudest = 0;
  try {
    const started = await record((seconds, peak) => {
      // A microphone can lose its first second: it records from the start, but
      // the person is asked to wait until it has surely settled.
      if (seconds >= WARMUP && !$("wait").hidden) {
        waiting(false);
        $("record-status").textContent = "Recording. Speak now.";
      }
      // The square root, so a quiet microphone visibly moves it too.
      $("level").value = Math.sqrt(peak);
      $("timer").textContent = seconds < WARMUP ? "" : `${(seconds - WARMUP).toFixed(1)} s`;
      loudest = Math.max(loudest, peak);
      if (seconds > WARMUP + 3 && loudest < 0.02) {
        $("record-error").textContent = "I can hardly hear you. Come closer, or check which microphone Windows uses.";
      } else if (loudest >= 0.02) {
        $("record-error").textContent = "";
      }
    }, keep);
    if (mine !== takes) return started.cancel();
    taking = started;
    ready("Stop");
  } catch (error) {
    cancelTake();
    $("record-error").textContent = {
      NotAllowedError: "The microphone was not allowed. Check Windows Settings, Privacy, Microphone.",
      NotFoundError: "No microphone was found.",
      NotReadableError: "The microphone is in use or not working.",
    }[error.name] ?? String(error);
  }
};

$("hear").onclick = () => attempt($("record-error"), () => invoke("play_take"));

// A wait written into the file by hand is offered too, or saving anything else
// would turn it into "never".
function show(select, seconds) {
  const value = String(seconds ?? "");
  if (![...select.options].some((o) => o.value === value)) {
    select.add(make("option", { value, textContent: `${value} seconds` }));
  }
  select.value = value;
}

async function general() {
  await attempt($("general-error"), async () => {
    const settings = await invoke("get_settings");
    show($("unused"), settings.unused_secs);
    show($("silent"), settings.silent_secs);
    $("keep-running").checked = settings.keep_running;
    modes = await invoke("run_modes");
    $("run").replaceChildren(...modes.map((mode) => {
      const why = mode.unavailable ? `: ${mode.unavailable}` : "";
      return make("option", { value: mode.id, textContent: mode.label + why, disabled: !!mode.unavailable });
    }));
    // A mode chosen elsewhere or by a newer version stays chosen.
    if (!modes.some((mode) => mode.id === settings.run)) {
      $("run").add(make("option", { value: settings.run, textContent: settings.run }));
    }
    $("run").value = settings.run;
    savedRun = settings.run;
  });
  trouble();
}

let modes = [];
// Kept so that saving before the list is filled does not lose the choice.
let savedRun = "cpu-int8";

/** Says so when the voices are not running the way that was chosen. */
async function trouble() {
  const why = await invoke("run_trouble");
  const text = why ? `Speaking on the CPU instead: ${why}` : "";
  // Only a change is written, or a screen reader would repeat it.
  if ($("run-trouble").textContent !== text) $("run-trouble").textContent = text;
}

// A mode can fail at any time: while it loads, or while a program is read to.
setInterval(() => {
  if (!$("general").hidden) trouble();
}, 2000);

$("test-speed").onclick = async () => {
  const button = $("test-speed");
  const body = $("speeds").querySelector("tbody");
  button.disabled = true;
  body.replaceChildren();
  $("speeds").hidden = false;
  let best = null;
  for (const mode of modes.filter((m) => !m.unavailable)) {
    $("testing").textContent = `Testing ${mode.label}…`;
    const time = make("td");
    const starts = make("td");
    const line = make("tr", {}, make("td", { textContent: mode.label }), time, starts);
    body.append(line);
    try {
      const speed = await invoke("test_speed", { id: mode.id });
      time.textContent = speed.secs_per_audio_sec.toFixed(2);
      starts.textContent = `${speed.load_secs.toFixed(0)} s`;
      if (!best || speed.secs_per_audio_sec < best.time) best = { time: speed.secs_per_audio_sec, line, mode };
    } catch (error) {
      time.textContent = String(error);
      time.colSpan = 2;
      time.className = "error";
      starts.remove();
    }
  }
  if (best) {
    best.line.classList.add("fastest");
    best.line.firstChild.append(" (fastest)");
  }
  $("testing").textContent = best ? `Done. Fastest: ${best.mode.label}.` : "Done.";
  button.disabled = false;
};

for (const id of ["unused", "silent", "keep-running", "run"]) {
  $(id).onchange = () => {
    const seconds = (id) => ($(id).value === "" ? null : Number($(id).value));
    const settings = {
      unused_secs: seconds("unused"),
      silent_secs: seconds("silent"),
      keep_running: $("keep-running").checked,
      run: $("run").value || savedRun,
    };
    savedRun = settings.run;
    attempt($("general-error"), () => invoke("set_settings", { settings }));
  };
}

list();
general();
