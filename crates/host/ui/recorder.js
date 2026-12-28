// The microphone: 44.1 kHz mono, as it sounds. The first WARMUP seconds are for
// it to settle, and twelve more for reading.
const RATE = 44100;
const WARMUP = 1.5;
const LONGEST = (WARMUP + 12) * RATE;

// Calls `progress(seconds, peak)` while recording and `ended(samples)` when it
// stops by itself or `stop()` is called. `cancel()` ends it with nothing.
async function record(progress, ended) {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: false, noiseSuppression: false, autoGainControl: false },
  });
  let context;
  const chunks = [];
  let length = 0;
  let over = false;
  const close = () => {
    over = true;
    for (const track of stream.getTracks()) track.stop();
    context?.close();
  };
  const stop = () => {
    if (over) return;
    close();
    const samples = new Int16Array(length);
    let at = 0;
    for (const chunk of chunks) {
      for (const s of chunk) samples[at++] = Math.round(Math.max(-1, Math.min(1, s)) * 32767);
    }
    ended(samples);
  };
  try {
    context = new AudioContext({ sampleRate: RATE });
    await context.audioWorklet.addModule("capture.js");
    const node = new AudioWorkletNode(context, "capture", { numberOfOutputs: 0 });
    node.port.onmessage = ({ data }) => {
      if (over) return;
      chunks.push(data);
      length += data.length;
      progress(length / RATE, data.reduce((peak, s) => Math.max(peak, Math.abs(s)), 0));
      if (length >= LONGEST) stop();
    };
    context.createMediaStreamSource(stream).connect(node);
  } catch (error) {
    close();
    throw error;
  }
  return { stop, cancel: () => over || close() };
}
