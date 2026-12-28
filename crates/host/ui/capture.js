// Runs beside the audio thread and hands the microphone's samples to the page.
registerProcessor("capture", class extends AudioWorkletProcessor {
  process(inputs) {
    const samples = inputs[0][0];
    if (samples) this.port.postMessage(samples.slice());
    return true;
  }
});
