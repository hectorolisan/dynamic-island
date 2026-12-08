// Synth soundtrack for the trailer. 120 BPM, A minor, 30 s. Run: node scripts/soundtrack.mjs
import { writeFileSync, mkdirSync } from "node:fs";

const SR = 44100;
const DUR = 30;
const N = SR * DUR;
const BEAT = 0.5;
const TAU = Math.PI * 2;

// seeded noise so every render is identical
let seed = 1337;
const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296) * 2 - 1;

const bus = () => [new Float32Array(N), new Float32Array(N)];
const drums = bus();
const music = bus(); // ducked by kick
const fx = bus();
const send = bus(); // reverb send

const mtof = (m) => 440 * 2 ** ((m - 69) / 12);
const idx = (t) => Math.round(t * SR);

function put(b, i, l, r = l) {
  if (i >= 0 && i < N) {
    b[0][i] += l;
    b[1][i] += r;
  }
}

// biquad from RBJ cookbook, coeffs may change per sample
function biquad() {
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  return (x, type, f, q = 0.707) => {
    const w = (TAU * Math.min(f, SR * 0.45)) / SR;
    const c = Math.cos(w), s = Math.sin(w), a = s / (2 * q);
    let b0, b1, b2;
    if (type === "lp") { b0 = (1 - c) / 2; b1 = 1 - c; b2 = b0; }
    else if (type === "hp") { b0 = (1 + c) / 2; b1 = -(1 + c); b2 = b0; }
    else { b0 = a; b1 = 0; b2 = -a; }
    const a0 = 1 + a, a1 = -2 * c, a2 = 1 - a;
    const y = (b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
    x2 = x1; x1 = x; y2 = y1; y1 = y;
    return y;
  };
}

// ---------- drums ----------
function kick(t, g = 1) {
  const s = idx(t);
  for (let i = 0, ph = 0; i < SR * 0.45; i++) {
    const tt = i / SR;
    ph += (TAU * (45 + 130 * Math.exp(-tt / 0.035))) / SR;
    const v = Math.sin(ph) * Math.exp(-tt / 0.22) + (i < 120 ? rnd() * 0.4 * (1 - i / 120) : 0);
    put(drums, s + i, Math.tanh(v * 1.6) * 0.9 * g);
  }
}

function clap(t, g = 1) {
  const s = idx(t);
  const f = biquad();
  for (let i = 0; i < SR * 0.3; i++) {
    const tt = i / SR;
    const burst = tt < 0.03 ? Math.exp(-((tt % 0.01) / 0.003)) : Math.exp(-(tt - 0.03) / 0.09);
    const v = f(rnd(), "bp", 1300, 1.2) * burst * 1.4 * g;
    put(drums, s + i, v * 0.9, v);
    put(send, s + i, v * 0.25);
  }
}

function hat(t, open = false, g = 1) {
  const s = idx(t);
  const f = biquad();
  const d = open ? 0.18 : 0.035;
  for (let i = 0; i < SR * d * 4; i++) {
    const v = f(rnd(), "hp", 8000) * Math.exp(-i / SR / d) * 0.35 * g;
    put(drums, s + i, v * (open ? 1 : 0.7), v);
  }
}

function snareRoll(t0, t1, g = 1) {
  const steps = 16;
  for (let k = 0; k < steps; k++) {
    const p = k / steps;
    const t = t0 + (t1 - t0) * (1 - (1 - p) ** 1.6);
    clap(t, (0.25 + 0.75 * p) * g);
  }
}

// ---------- fx ----------
function impact(t, g = 1) {
  const s = idx(t);
  const f = biquad(), h = biquad();
  for (let i = 0, ph = 0; i < SR * 2.6; i++) {
    const tt = i / SR;
    ph += (TAU * (32 + 60 * Math.exp(-tt / 0.08))) / SR;
    const sub = Math.sin(ph) * Math.exp(-tt / 0.9);
    const body = f(rnd(), "lp", 200 + 3000 * Math.exp(-tt / 0.06)) * Math.exp(-tt / 0.25);
    const crash = h(rnd(), "hp", 5000) * Math.exp(-tt / 0.9) * 0.35;
    const v = (Math.tanh(sub * 1.8) * 0.9 + body * 1.2) * g;
    put(fx, s + i, v + crash * g, v + crash * g * 0.9);
    put(send, s + i, (body + crash) * 0.5 * g);
  }
}

function riser(t0, t1, g = 1) {
  const s = idx(t0), len = idx(t1) - s;
  const f = biquad();
  for (let i = 0, ph = 0; i < len; i++) {
    const p = i / len;
    ph += (TAU * (180 + 1800 * p * p)) / SR;
    const n = f(rnd(), "bp", 300 + 7000 * p * p, 2.5);
    const v = (n * 1.4 + Math.sin(ph) * 0.12) * p ** 2 * g;
    put(fx, s + i, v * (1 - 0.3 * p), v);
    put(send, s + i, v * 0.4);
  }
}

function whoosh(t, g = 1, d = 0.45) {
  const s = idx(t - d * 0.6);
  const len = d * SR;
  const f = biquad();
  for (let i = 0; i < len; i++) {
    const p = i / len;
    const v = f(rnd(), "bp", 400 + 5000 * Math.sin(Math.PI * p), 1.8) * Math.sin(Math.PI * p) ** 2 * 0.9 * g;
    put(fx, s + i, v * (1 - p), v * p);
  }
}

function ding(t, g = 1) {
  const s = idx(t);
  for (let i = 0; i < SR * 1.2; i++) {
    const tt = i / SR;
    const v = (Math.sin(TAU * 1318.5 * tt) + 0.6 * Math.sin(TAU * 1975.5 * tt) + 0.3 * Math.sin(TAU * 2637 * tt)) *
      Math.exp(-tt / 0.35) * 0.16 * g;
    put(fx, s + i, v);
    put(send, s + i, v * 0.6);
  }
}

function tick(t, g = 1) {
  const s = idx(t);
  const f = biquad();
  for (let i = 0; i < SR * 0.02; i++) {
    const v = f(rnd(), "hp", 3000) * Math.exp(-i / SR / 0.004) * 0.5 * g;
    put(fx, s + i, v * 0.8, v);
  }
}

function pop(t, g = 1) {
  const s = idx(t);
  for (let i = 0, ph = 0; i < SR * 0.15; i++) {
    const tt = i / SR;
    ph += (TAU * (300 + 900 * Math.exp(-tt / 0.02))) / SR;
    put(fx, s + i, Math.sin(ph) * Math.exp(-tt / 0.05) * 0.45 * g);
  }
}

// ---------- tonal ----------
const CHORDS = [
  [57, 60, 64], // Am
  [53, 57, 60], // F
  [55, 60, 64], // C
  [55, 59, 62], // G
];
const ROOTS = [33, 29, 36, 31];
const chordAt = (t) => ((Math.floor(t / 2) % 4) + 4) % 4;

function saw(ph) {
  return 2 * (ph - Math.floor(ph + 0.5));
}

function pad(t0, t1, g = 1, cutoff = 1400) {
  const s = idx(t0), len = idx(t1) - s;
  const fl = biquad(), fr = biquad();
  const phs = new Float64Array(18);
  for (let i = 0; i < len; i++) {
    const t = t0 + i / SR;
    const notes = CHORDS[chordAt(t)];
    let l = 0, r = 0;
    notes.forEach((m, n) => {
      [-0.12, 0, 0.12].forEach((det, d) => {
        const k = n * 3 + d;
        phs[k] += mtof(m + det) / SR;
        const v = saw(phs[k]);
        if (d === 0) { l += v; r += v; } else if (d === 1) l += v; else r += v;
      });
    });
    const env = Math.min(1, i / (SR * 0.8)) * Math.min(1, (len - i) / (SR * 1.2));
    const c = cutoff * (1 + 0.25 * Math.sin(TAU * 0.25 * t));
    const vl = fl(l, "lp", c) * 0.05 * env * g, vr = fr(r, "lp", c) * 0.05 * env * g;
    put(music, s + i, vl, vr);
    put(send, s + i, (vl + vr) * 0.6);
  }
}

function bass(t0, t1, g = 1) {
  const f = biquad();
  for (let t = t0; t < t1 - 1e-6; t += BEAT / 2) {
    const s = idx(t);
    const root = ROOTS[chordAt(t)];
    const off = Math.round((t - t0) / (BEAT / 2)) % 2 === 1;
    const len = SR * 0.24;
    for (let i = 0, ph = 0, ph2 = 0; i < len; i++) {
      const tt = i / SR;
      ph += mtof(root + (off ? 12 : 0)) / SR;
      ph2 += mtof(root) / 2 / SR;
      const v = f(saw(ph) + Math.sin(TAU * ph2) * 0.8, "lp", 180 + 1400 * Math.exp(-tt / 0.06), 1.4) *
        Math.min(1, i / 60) * Math.exp(-tt / 0.18) * 0.55 * g;
      put(music, s + i, v);
    }
  }
}

function arp(t0, t1, g = 1, open = 1) {
  const pattern = [0, 1, 2, 3, 2, 1, 3, 2];
  let k = 0;
  for (let t = t0; t < t1 - 1e-6; t += BEAT / 4, k++) {
    const notes = CHORDS[chordAt(t)];
    const p = pattern[k % pattern.length];
    const m = (p === 3 ? notes[0] + 12 : notes[p]) + 12;
    const s = idx(t);
    const f = biquad();
    const pan = k % 2 ? 0.7 : 1;
    for (let i = 0, ph = 0; i < SR * 0.22; i++) {
      const tt = i / SR;
      ph += mtof(m) / SR;
      const sq = (ph % 1 < 0.5 ? 1 : -1) * 0.5 + saw(ph * 1.003) * 0.5;
      const v = f(sq, "lp", (600 + 4200 * Math.exp(-tt / 0.05)) * open) * Math.exp(-tt / 0.09) * 0.14 * g;
      put(music, s + i, v * pan, v * (1.7 - pan));
      put(send, s + i, v * 0.7);
      // ping-pong echo, dotted eighth
      put(music, s + i + idx(0.375), v * 0.25 * (1.7 - pan), v * 0.25 * pan);
    }
  }
}

function stab(t, g = 1) {
  const notes = CHORDS[chordAt(t)];
  const s = idx(t);
  const f = biquad();
  for (let i = 0; i < SR * 0.5; i++) {
    const tt = i / SR;
    let v = 0;
    notes.forEach((m) => { v += saw((mtof(m + 12) * tt) % 1) + saw((mtof(m + 12.1) * tt) % 1); });
    v = f(v, "lp", 900 + 6000 * Math.exp(-tt / 0.07)) * Math.exp(-tt / 0.16) * 0.09 * g;
    put(music, s + i, v);
    put(send, s + i, v * 0.8);
  }
}

// ---------- arrangement (must match index.html timings) ----------
// 0–4: cold open, typing
impact(0.0, 0.55);
pad(0.0, 8.2, 0.8, 700);
const TYPE1 = [0.5, 1.3], TYPE2 = [1.7, 2.9];
for (let k = 0; k < 13; k++) tick(TYPE1[0] + ((TYPE1[1] - TYPE1[0]) * k) / 13, 0.8);
for (let k = 0; k < 16; k++) tick(TYPE2[0] + ((TYPE2[1] - TYPE2[0]) * k) / 16, 0.8);
whoosh(3.75, 0.9, 0.5);
// 4–8: pill drops, build
impact(4.0, 0.35);
pop(4.55, 1);
for (let t = 4; t < 8; t += BEAT) kick(t, t < 6 ? 0.45 : 0.7);
for (let t = 6; t < 8; t += BEAT) hat(t + BEAT / 2, false, 0.8);
riser(5.6, 8.0, 0.9);
snareRoll(7.0, 7.95, 0.8);
tick(6.4, 0.6);
// 8–20: drop, tab every 2 s
impact(8.0, 1);
for (let t = 8; t < 27; t += BEAT) kick(t);
for (let t = 8.5; t < 27; t += 2 * BEAT) clap(t, 0.8);
for (let t = 8; t < 27; t += BEAT / 2) hat(t, Math.round((t - 8) / (BEAT / 2)) % 2 === 1, 0.6);
bass(8, 27, 1);
arp(8, 20, 1, 1);
pad(8, 27.2, 0.9, 1800);
for (let t = 10; t < 20; t += 2) whoosh(t, 0.8);
ding(14.55, 1);
ding(15.05, 0.6);
pop(17.0, 0.8);
// 20–24: spec slam
for (const t of [20, 20.5, 21, 21.5]) { stab(t, 1.2); whoosh(t, 0.5, 0.25); }
impact(22.0, 0.6);
for (const t of [22.75, 23.0, 23.25]) pop(t, 0.9);
riser(22.5, 24.0, 0.8);
// 24–30: accent cycle, logo
impact(24.0, 0.9);
arp(24, 27, 1, 1.2);
riser(25.6, 27.0, 0.7);
snareRoll(26.25, 26.95, 0.7);
impact(27.0, 1.2);
stab(27.0, 1.4);

// ---------- mix ----------
// sidechain from the kick grid
const duck = new Float32Array(N).fill(1);
for (let t = 4; t < 27; t += BEAT) {
  const s = idx(t);
  for (let i = 0; i < SR * BEAT && s + i < N; i++) duck[s + i] = Math.min(duck[s + i], 1 - 0.75 * Math.exp(-i / SR / 0.09));
}

// Schroeder reverb on the send
function reverb([inL, inR]) {
  const out = bus();
  const combs = [1557, 1617, 1491, 1422, 1277, 1356];
  const aps = [225, 556];
  for (const [ch, inp] of [[0, inL], [1, inR]]) {
    const acc = new Float32Array(N);
    combs.forEach((len, k) => {
      const L = len + ch * 23;
      const buf = new Float32Array(L);
      let p = 0, lp = 0;
      for (let i = 0; i < N; i++) {
        const y = buf[p];
        lp = y * 0.7 + lp * 0.3;
        buf[p] = inp[i] + lp * (0.84 - k * 0.004);
        acc[i] += y;
        p = (p + 1) % L;
      }
    });
    for (const len of aps) {
      const buf = new Float32Array(len);
      let p = 0;
      for (let i = 0; i < N; i++) {
        const b = buf[p];
        const y = -acc[i] + b;
        buf[p] = acc[i] + b * 0.5;
        acc[i] = y;
        p = (p + 1) % len;
      }
    }
    for (let i = 0; i < N; i++) out[ch][i] = acc[i] * 0.06;
  }
  return out;
}

const verb = reverb(send);
const L = new Float32Array(N), R = new Float32Array(N);
for (let i = 0; i < N; i++) {
  const fade = Math.min(1, (N - i) / (SR * 1.5));
  for (const ch of [0, 1]) {
    const v = drums[ch][i] + music[ch][i] * duck[i] + fx[ch][i] + verb[ch][i];
    (ch ? R : L)[i] = Math.tanh(v * 1.3) * fade;
  }
}
let peak = 0;
for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const gain = 0.89 / peak;

// 16-bit stereo WAV
const data = Buffer.alloc(N * 4);
for (let i = 0; i < N; i++) {
  data.writeInt16LE(Math.round(L[i] * gain * 32767), i * 4);
  data.writeInt16LE(Math.round(R[i] * gain * 32767), i * 4 + 2);
}
const h = Buffer.alloc(44);
h.write("RIFF", 0); h.writeUInt32LE(36 + data.length, 4); h.write("WAVE", 8);
h.write("fmt ", 12); h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20); h.writeUInt16LE(2, 22);
h.writeUInt32LE(SR, 24); h.writeUInt32LE(SR * 4, 28); h.writeUInt16LE(4, 32); h.writeUInt16LE(16, 34);
h.write("data", 36); h.writeUInt32LE(data.length, 40);
mkdirSync(new URL("../assets/", import.meta.url), { recursive: true });
writeFileSync(new URL("../assets/soundtrack.wav", import.meta.url), Buffer.concat([h, data]));
console.log("assets/soundtrack.wav", (N / SR).toFixed(1) + "s");
