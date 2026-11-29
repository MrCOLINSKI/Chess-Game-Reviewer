// Board sounds, synthesized with Web Audio (no audio files to download or license).
let ctx = null;

function ac() {
  if (!ctx) {
    const C = self.AudioContext || self.webkitAudioContext;
    if (!C) return null;
    ctx = new C();
  }
  if (ctx.state === "suspended") ctx.resume();
  return ctx;
}

let noise = null;
function noiseBuf(c) {
  if (!noise) {
    noise = c.createBuffer(1, c.sampleRate * 0.25, c.sampleRate);
    const d = noise.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
  }
  return noise;
}

// Wooden "tock": a filtered noise burst plus a short low thump.
function knock(c, t, pitch, vol) {
  const n = c.createBufferSource();
  n.buffer = noiseBuf(c);
  const bp = c.createBiquadFilter();
  bp.type = "bandpass"; bp.frequency.value = pitch; bp.Q.value = 3;
  const g = c.createGain();
  g.gain.setValueAtTime(vol, t);
  g.gain.exponentialRampToValueAtTime(0.001, t + 0.07);
  n.connect(bp).connect(g).connect(c.destination);
  n.start(t); n.stop(t + 0.08);

  const o = c.createOscillator();
  o.frequency.setValueAtTime(pitch / 8, t);
  o.frequency.exponentialRampToValueAtTime(pitch / 16, t + 0.08);
  const og = c.createGain();
  og.gain.setValueAtTime(vol * 0.9, t);
  og.gain.exponentialRampToValueAtTime(0.001, t + 0.09);
  o.connect(og).connect(c.destination);
  o.start(t); o.stop(t + 0.1);
}

function tone(c, t, freq, dur, vol, type = "sine") {
  const o = c.createOscillator();
  o.type = type; o.frequency.value = freq;
  const g = c.createGain();
  g.gain.setValueAtTime(0.0001, t);
  g.gain.exponentialRampToValueAtTime(vol, t + 0.01);
  g.gain.exponentialRampToValueAtTime(0.001, t + dur);
  o.connect(g).connect(c.destination);
  o.start(t); o.stop(t + dur + 0.02);
}

// kind: move | capture | castle | check | promote | wrong | solved
export function sfx(kind) {
  const c = ac();
  if (!c) return;
  const t = c.currentTime + 0.005;
  switch (kind) {
    case "capture": knock(c, t, 1500, 0.9); knock(c, t + 0.035, 900, 0.6); break;
    case "castle": knock(c, t, 1900, 0.7); knock(c, t + 0.09, 1700, 0.7); break;
    case "check": knock(c, t, 1900, 0.7); tone(c, t + 0.02, 880, 0.18, 0.12, "triangle"); break;
    case "promote": knock(c, t, 1900, 0.7); tone(c, t + 0.03, 660, 0.12, 0.1); tone(c, t + 0.1, 990, 0.18, 0.1); break;
    case "wrong": tone(c, t, 220, 0.16, 0.16, "square"); tone(c, t + 0.12, 165, 0.22, 0.14, "square"); break;
    case "solved": tone(c, t, 523, 0.18, 0.14, "triangle"); tone(c, t + 0.1, 659, 0.18, 0.14, "triangle"); tone(c, t + 0.2, 784, 0.32, 0.16, "triangle"); break;
    default: knock(c, t, 1900, 0.7);
  }
}
