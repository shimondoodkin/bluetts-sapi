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
  const error = make("p", { className: "error" });
  const change = (command, args) => attempt(error, () => invoke(command, { id: voice.id, ...args }));

  const on = make("input", { type: "checkbox", checked: voice.enabled, title: "Offer to programs" });
  on.onchange = () => change("set_enabled", { enabled: on.checked });

  const name = make("input", { type: "text", value: voice.name, dir: "auto", maxLength: 60, ariaLabel: "Name" });
  name.onchange = () => change("rename", { name: name.value });

  const shown = make("span", { className: "speed", textContent: voice.speed.toFixed(2) });
  const speed = make("input", { type: "range", min: 0.5, max: 2, step: 0.05, value: voice.speed, ariaLabel: "Speed" });
  speed.oninput = () => (shown.textContent = Number(speed.value).toFixed(2));
  speed.onchange = () => change("set_speed", { speed: Number(speed.value) });

  const latin = make("select", { title: "Language of text in Latin letters" },
    ...LANGUAGES.map(([value, textContent]) => make("option", { value, textContent })));
  latin.value = voice.latin_lang;
  latin.onchange = () => change("set_latin", { lang: latin.value });

  const play = make("button", { textContent: "Preview" });
  play.onclick = async () => {
    play.disabled = true;
    await change("preview_voice");
    play.disabled = false;
  };

  const item = make("li", {}, on, name, speed, shown, latin, play);
  if (!(await invoke("built_in", { id: voice.id }))) {
    const remove = make("button", { textContent: "Delete" });
    // Two clicks: the page has no dialog of its own to ask with.
    remove.onclick = async () => {
      if (remove.textContent === "Delete") {
        remove.textContent = "Really delete?";
        setTimeout(() => (remove.textContent = "Delete"), 4000);
        return;
      }
      await change("delete");
      await list();
    };
    item.append(remove);
  }
  item.append(error);
  return item;
}

async function list() {
  await attempt($("voices-error"), async () => {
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
    if (tab.dataset.tab === "voices") list();
  };
}

let recording = null;
let made = null;

$("pick").onclick = async () => {
  const path = await invoke("pick_recording");
  if (!path) return;
  recording = path;
  $("picked").textContent = path.split("\\").pop();
  $("make").disabled = false;
  if (!$("new-name").value) $("new-name").value = $("picked").textContent.replace(/\.[^.]*$/, "").slice(0, 60);
};

$("make").onclick = async () => {
  $("make").disabled = true;
  $("make").textContent = "Making the voice…";
  const gender = document.querySelector('input[name="gender"]:checked').value;
  const voice = await attempt($("add-error"), () =>
    invoke("add_voice", { recording, name: $("new-name").value, gender }));
  $("make").textContent = "Make the voice";
  $("make").disabled = false;
  if (!voice) return;
  made = voice;
  $("made-name").textContent = `${voice.name} is ready.`;
  $("made").hidden = false;
  $("make").disabled = true;
};

const done = () => {
  invoke("stop_preview");
  made = recording = null;
  $("made").hidden = true;
  $("picked").textContent = $("new-name").value = "";
};

$("listen").onclick = async () => {
  $("listen").disabled = true;
  await attempt($("add-error"), () => invoke("preview_voice", { id: made.id }));
  $("listen").disabled = false;
};
$("keep").onclick = done;
$("discard").onclick = async () => {
  await attempt($("add-error"), () => invoke("delete", { id: made.id }));
  done();
};

async function general() {
  await attempt($("general-error"), async () => {
    const settings = await invoke("get_settings");
    $("unused").value = settings.unused_secs ?? "";
    $("silent").value = settings.silent_secs ?? "";
    $("keep-running").checked = settings.keep_running;
  });
}

for (const id of ["unused", "silent", "keep-running"]) {
  $(id).onchange = () => {
    const seconds = (id) => ($(id).value === "" ? null : Number($(id).value));
    const settings = {
      unused_secs: seconds("unused"),
      silent_secs: seconds("silent"),
      keep_running: $("keep-running").checked,
    };
    attempt($("general-error"), () => invoke("set_settings", { settings }));
  };
}

list();
general();
