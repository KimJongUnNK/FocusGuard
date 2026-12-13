// Focus Guard Web: reine Logik ohne Oberfläche. Gleiche Regeln wie die App (src/timefmt.rs, src/session.rs,
// src/stats.rs, src/alarm.rs), damit beide gleich rechnen. Getestet mit tools/site-test.mjs (node --test).

export const MIN_MINUTES = 1;
export const MAX_MINUTES = 24 * 60;
export const STEP = 5;
export const PRESETS = [15, 25, 45, 60, 90, 120];
export const MAX_PAUSE_SECS = 15 * 60;
export const STREAK_MIN = 5;
export const PHRASE = "ICH BRECHE MEINEN FOKUS AB";
export const MIN_REASON = 10;
export const COUNTDOWN_S = 30;
const DAY = 86400;
const WEEKDAYS = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

// ---------- Zeit anzeigen und eintippen ----------

/** 754 -> "12:34", 3754 -> "1:02:34" (aufgerundet: "00:00" erst, wenn wirklich vorbei) */
export function fmtClock(sec) {
  const s = Math.ceil(Math.max(0, sec));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
  const p = (n) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${p(m)}:${p(r)}` : `${p(m)}:${p(r)}`;
}

/** 45 -> "45 min", 90 -> "1 h 30", 120 -> "2 h" */
export function fmtMinutes(m) {
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60), r = m % 60;
  return r === 0 ? `${h} h` : `${h} h ${String(r).padStart(2, "0")}`;
}

/** Schnellwahl: 15, 25, 45, 1h, 1h30, 2h */
export function fmtChip(m) {
  if (m < 60) return String(m);
  const h = Math.floor(m / 60), r = m % 60;
  return r === 0 ? `${h}h` : `${h}h${String(r).padStart(2, "0")}`;
}

/** Nächster Schritt im 5er-Raster, auch von einer eigenen Zeit (52 -> 55 / 50). */
export function stepMinutes(m, up) {
  const n = up ? (Math.floor(m / STEP) + 1) * STEP : Math.floor(Math.max(0, m - 1) / STEP) * STEP;
  return Math.min(MAX_MINUTES, Math.max(MIN_MINUTES, n));
}

const allDigits = (s) => s.length > 0 && /^[0-9]+$/.test(s);

function splitNumber(s) {
  let end = 0;
  while (end < s.length && /[0-9.,]/.test(s[end])) end++;
  const num = s.slice(0, end);
  if (!num || !/^[0-9]/.test(num) || (num.match(/[.,]/g) || []).length > 1) return null;
  return [num, s.slice(end)];
}

function stripAny(s, prefixes) {
  for (const p of prefixes) if (s.startsWith(p)) return s.slice(p.length);
  return null;
}

const MIN_UNITS = ["", "m", "min", "minute", "minuten"];

/** Eigene Zeit lesen: "50", "50 min", "1:15", "1h", "1h30", "1,5 h", "2 std 10", "90m". Ungültig -> null. */
export function parseMinutes(text) {
  const t = String(text).trim().toLowerCase();
  if (!t) return null;
  let v;
  const colon = t.indexOf(":");
  if (colon >= 0) {
    const h = t.slice(0, colon).trim(), m = t.slice(colon + 1).trim();
    if (!h || !m || h.length > 2 || m.length > 2 || !allDigits(h) || !allDigits(m)) return null;
    const mm = Number(m);
    if (mm >= 60) return null;
    v = Number(h) * 60 + mm;
  } else {
    const sp = splitNumber(t);
    if (!sp) return null;
    const rest = sp[1].trim();
    const num = sp[0].replace(",", ".");
    const x = Number(num);
    if (!Number.isFinite(x)) return null;
    const after = stripAny(rest, ["stunden", "stunde", "std", "h"]);
    if (after !== null) {
      const a = after.trim();
      if (!a) {
        v = x * 60;
      } else {
        const sp2 = splitNumber(a);
        if (!sp2) return null;
        const [mm, unit] = sp2;
        if (/[.,]/.test(mm) || !MIN_UNITS.includes(unit.trim())) return null;
        v = x * 60 + Number(mm);
      }
    } else if (MIN_UNITS.includes(rest) && !num.includes(".")) {
      v = x;
    } else {
      return null;
    }
  }
  v = Math.round(v);
  return v >= MIN_MINUTES && v <= MAX_MINUTES ? v : null;
}

// ---------- Session ----------
// Zeiten in Sekunden (Unix). Der Timer rechnet mit Uhrzeiten, nicht mit Ticks: läuft weiter, auch wenn
// iOS die Seite schlafen legt, und übersteht Neuladen.

export function startSession(now, minutes, profile) {
  const m = Math.min(MAX_MINUTES, Math.max(MIN_MINUTES, Math.round(minutes)));
  return { start: now, end: now + m * 60, plannedMin: m, profile, pausedAt: null, pausedTotal: 0, pauses: 0, leaves: [], leftAt: null };
}

/** Ende inkl. laufender Pause (eine Pause schiebt das Ende nach hinten). */
export function effectiveEnd(s, now) {
  return s.pausedAt != null ? s.end + Math.max(0, Math.min(now - s.pausedAt, MAX_PAUSE_SECS)) : s.end;
}

export function remaining(s, now) {
  const ref = s.pausedAt != null ? s.pausedAt : now;
  return Math.max(0, s.end - ref);
}

export const expired = (s, now) => s.pausedAt == null && now >= s.end;

export function pauseLeft(s, now) {
  return s.pausedAt == null ? null : Math.max(0, MAX_PAUSE_SECS - (now - s.pausedAt));
}

export function pause(s, now) {
  if (s.pausedAt != null || expired(s, now)) return s;
  return { ...s, pausedAt: now, pauses: s.pauses + 1, leftAt: null };
}

export function resume(s, now) {
  if (s.pausedAt == null) return s;
  const d = Math.max(0, Math.min(now - s.pausedAt, MAX_PAUSE_SECS));
  return { ...s, end: s.end + d, pausedTotal: s.pausedTotal + d, pausedAt: null };
}

/** Handy-Modus: App im Fokus verlassen (nicht in der Pause). */
export function leave(s, now) {
  if (s.pausedAt != null || s.leftAt != null || expired(s, now)) return s;
  return { ...s, leftAt: now };
}

/** Zurück in der App: Ausflug wird gezählt (unter 3 s zählt nicht: Benachrichtigung, Kontrollzentrum). */
export function back(s, now) {
  if (s.leftAt == null) return { s, secs: 0 };
  const secs = Math.max(0, Math.min(now, s.end) - s.leftAt);
  const leaves = secs >= 3 ? [...s.leaves, { at: s.leftAt, secs: Math.round(secs) }] : s.leaves;
  return { s: { ...s, leftAt: null, leaves }, secs: secs >= 3 ? secs : 0 };
}

/** "War nur der Bildschirm": den zuletzt gezählten Ausflug zurücknehmen. iOS meldet Bildschirm-aus und
 *  App-Wechsel gleich, das lässt sich nicht unterscheiden; deshalb entscheidet man beim Zurückkommen selbst. */
export function unleave(s) {
  if (!s.leaves.length) return s;
  return { ...s, leaves: s.leaves.slice(0, -1) };
}

/** Fokus beenden: Eintrag für die Statistik. reason: "timer" | "emergency" */
export function finish(s, now, reason, note = "") {
  const { s: t } = back(s, now);
  const eff = effectiveEnd(t, now);
  const end = reason === "timer" ? Math.min(now, eff) : now;
  const paused = t.pausedTotal + (t.pausedAt != null ? Math.max(0, Math.min(end - t.pausedAt, MAX_PAUSE_SECS)) : 0);
  return {
    start: t.start,
    end,
    plannedMin: t.plannedMin,
    profile: t.profile,
    endedBy: reason,
    note,
    paused,
    leaves: t.leaves.length,
    leftSecs: t.leaves.reduce((a, l) => a + l.secs, 0),
  };
}

export const focusMin = (r) => Math.max(0, (r.end - r.start - r.paused) / 60);

// ---------- Statistik ----------

/** offset: Sekunden östlich von UTC (Wien im Winter: 3600). */
export function overview(records, now, offset) {
  const day = (ts) => Math.floor((ts + offset) / DAY);
  const today = day(now);
  const inWeek = (ts) => today - day(ts) >= 0 && today - day(ts) < 7;
  const perDay = new Map();
  const o = { weekMin: 0, totalMin: 0, totalSessions: 0, bestMin: 0, sessionsWeek: 0, doneWeek: 0, emergenciesWeek: 0, leavesWeek: 0, cutMinWeek: 0, streak: 0, days: [] };
  for (const r of records) {
    const m = focusMin(r);
    perDay.set(day(r.start), (perDay.get(day(r.start)) || 0) + m);
    o.totalMin += m;
    o.totalSessions += 1;
    o.bestMin = Math.max(o.bestMin, m);
    if (inWeek(r.start)) {
      o.weekMin += m;
      o.sessionsWeek += 1;
      o.leavesWeek += r.leaves || 0;
      if (r.profile === "schneiden") o.cutMinWeek += m;
      if (r.endedBy === "timer") o.doneWeek += 1;
      else o.emergenciesWeek += 1;
    }
  }
  for (let back = 6; back >= 0; back--) {
    const d = today - back;
    o.days.push({ label: WEEKDAYS[(((d + 3) % 7) + 7) % 7], minutes: perDay.get(d) || 0, today: back === 0 });
  }
  const learned = (d) => (perDay.get(d) || 0) >= STREAK_MIN;
  let d = learned(today) ? today : today - 1;
  while (learned(d)) {
    o.streak += 1;
    d -= 1;
  }
  return o;
}

/** "Fertig"-Text wie in der App. */
export function finishText(rec, profileName, streak, phoneMode) {
  const mins = Math.round(focusMin(rec));
  let x = "";
  if (phoneMode) {
    x = rec.leaves === 0 ? "Kein einziges Mal rausgegangen. Stark." : rec.leaves === 1 ? "1 Mal aus der App raus." : `${rec.leaves} Mal aus der App raus.`;
  }
  const serie = streak >= 2 ? ` ${streak} Tage in Folge!` : "";
  return `${mins} Min. ${profileName} geschafft. ${x}${serie}`.replace(/\s+/g, " ").trim();
}

// ---------- Notausstieg ----------

export const reasonOk = (r) => String(r).trim().length >= MIN_REASON;
export const phraseOk = (p) => String(p).trim().toUpperCase() === PHRASE;

// ---------- Fertig-Töne (gleiche Synthese wie src/alarm.rs) ----------

export const RATE = 22050;
export const SOUNDS = ["pling", "glocke", "gong", "marimba", "fanfare", "wecker", "eigen", "aus"];
export const SOUND_NAMES = { pling: "Pling", glocke: "Glocke", gong: "Gong", marimba: "Marimba", fanfare: "Fanfare", wecker: "Wecker", eigen: "Eigener Ton", aus: "Aus" };
/** Eigener Ton: längstes Stück, das gespielt wird (wie in der App), und größte Datei */
export const CUSTOM_MAX_SECS = 120;
export const CUSTOM_MAX_BYTES = 15 * 1024 * 1024;
/** Wählbare Längen für den Ausschnitt des eigenen Tons (Sekunden) */
export const CLIP_LENGTHS = [5, 10, 20, 30, 60, 120];
/** "20 s", "1 Min.", "2 Min." */
export const clipLabel = (l) => (l < 60 ? `${l} s` : `${l / 60} Min.`);

/** Ausschnitt auf die Datei begrenzen: [start, länge] */
export function clampClip(total, start, len) {
  const l = Math.max(0.1, Math.min(len, total));
  const s = Math.min(Math.max(0, start), Math.max(0, total - l));
  return [s, l];
}

/** Lautstärke-Verlauf (RMS) für die Wellenform: n Werte 0..1 */
export function peaksOf(samples, n) {
  const per = Math.max(1, Math.floor(samples.length / n));
  const out = new Array(n).fill(0);
  let max = 1e-9;
  for (let i = 0; i < n; i++) {
    const a = Math.min(samples.length, i * per), b = Math.min(samples.length, (i + 1) * per);
    let sq = 0;
    for (let k = a; k < b; k++) sq += samples[k] * samples[k];
    out[i] = Math.sqrt(sq / Math.max(1, b - a));
    max = Math.max(max, out[i]);
  }
  return out.map((v) => v / max);
}

/** Vorschlag: wo die Datei über `len` Sekunden am lautesten ist (meist der Refrain). Wie in der App. */
export function loudestStart(samples, rate, len) {
  const total = samples.length / rate;
  if (total <= len) return 0;
  const n = Math.ceil(total);
  const p = peaksOf(samples, n);
  const w = Math.min(n, Math.max(1, Math.round(len)));
  let best = 0, bestSum = -1;
  for (let i = 0; i + w <= n; i++) {
    let sum = 0;
    for (let k = i; k < i + w; k++) sum += p[k];
    if (sum > bestSum) { bestSum = sum; best = i; }
  }
  return clampClip(total, (best * total) / n, len)[0];
}
export const DURATIONS = [[0, "Einmal"], [5, "5 s"], [10, "10 s"], [30, "30 s"], [60, "1 Min."], [-1, "Bis ich klicke"]];

function render(total, notes) {
  const n = Math.floor(RATE * total);
  const buf = new Float32Array(n);
  for (const [start, f, vol, decay, partials] of notes) {
    const s0 = Math.floor(start * RATE);
    for (let k = s0; k < n; k++) {
      const t = (k - s0) / RATE;
      const attack = Math.min(t * 400, 1);
      let x = 0;
      for (const [mul, amp, extra] of partials) x += amp * Math.exp(-(decay + extra) * t) * Math.sin(2 * Math.PI * f * mul * t);
      buf[k] += vol * attack * x;
    }
  }
  let peak = 1e-9;
  for (const v of buf) peak = Math.max(peak, Math.abs(v));
  const fade = Math.min(Math.floor(RATE / 20), n);
  for (let k = 0; k < n; k++) {
    const tail = k + fade > n ? (n - k) / fade : 1;
    buf[k] = Math.max(-1, Math.min(1, (buf[k] / peak) * 0.8 * tail));
  }
  return buf;
}

function pling() {
  const n = Math.floor((RATE * 7) / 10);
  const buf = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const [f, t0] = t < 0.25 ? [1046.5, 0] : [1568.0, 0.25];
    const local = t - t0;
    const env = Math.min(local * 200, 1) * Math.exp(-local * 6);
    buf[i] = 0.3 * env * Math.sin(2 * Math.PI * f * t);
  }
  return buf;
}

function wecker() {
  const n = Math.floor(RATE * 1.3);
  const buf = new Float32Array(n);
  for (let k = 0; k < n; k++) {
    const t = k / RATE;
    const slot = t / 0.15;
    const fr = slot - Math.floor(slot);
    const on = slot < 4 && fr < 0.55;
    const local = fr * 0.15;
    const env = on ? Math.max(0, Math.min(local * 300, 1, (0.0825 - local) * 300)) : 0;
    const x = Math.sin(2 * Math.PI * 2000 * t) + 0.3 * Math.sin(2 * Math.PI * 6000 * t);
    buf[k] = Math.max(-1, Math.min(1, 0.55 * env * x));
  }
  return buf;
}

/** Ton als Samples (RATE Hz, mono, -1..1). "aus" -> null. */
export function soundSamples(name) {
  switch (name) {
    case "pling": return pling();
    case "glocke": {
      const P = [[0.5, 0.35, 0], [1, 1, 0], [1.19, 0.4, 0.6], [1.5, 0.35, 1], [2, 0.3, 1.5], [2.74, 0.2, 2.5], [4.07, 0.1, 4]];
      return render(2.6, [[0, 659.3, 1, 1.6, P]]);
    }
    case "gong": {
      const P = [[1, 1, 0], [1.006, 0.6, 0], [1.48, 0.45, 0.4], [2.09, 0.3, 0.8], [2.95, 0.15, 1.6], [4.2, 0.08, 2.5]];
      return render(3.2, [[0, 130.8, 1, 1, P]]);
    }
    case "marimba": {
      const P = [[1, 1, 0], [4, 0.25, 18], [10, 0.06, 40]];
      return render(1.8, [[0, 523.3, 1, 6, P], [0.16, 659.3, 1, 6, P], [0.32, 784, 1, 6, P], [0.52, 1046.5, 1.1, 4, P]]);
    }
    case "fanfare": {
      const P = [[1, 1, 0], [2, 0.55, 0.3], [3, 0.35, 0.6], [4, 0.2, 1], [5, 0.12, 1.5]];
      return render(2.0, [[0, 392, 0.8, 7, P], [0.14, 523.3, 0.8, 7, P], [0.28, 659.3, 0.8, 7, P], [0.46, 784, 1, 1.6, P], [0.46, 523.3, 0.5, 1.6, P]]);
    }
    case "wecker": return wecker();
    default: return null;
  }
}

// ---------- Gespeicherter Zustand ----------

export const DEFAULT_SETTINGS = { minutes: 45, profile: "lernen", sound: "pling", soundSecs: 0, phoneMode: true, customName: "", customStart: 0, customLen: 20 };

/** Gespeichertes einlesen und alles Unsinnige durch Vorgaben ersetzen. */
export function sanitizeSettings(raw) {
  const s = { ...DEFAULT_SETTINGS, ...(raw && typeof raw === "object" ? raw : {}) };
  const m = Number(s.minutes);
  s.minutes = Number.isFinite(m) ? Math.min(MAX_MINUTES, Math.max(MIN_MINUTES, Math.round(m))) : DEFAULT_SETTINGS.minutes;
  if (!["lernen", "schneiden"].includes(s.profile)) s.profile = DEFAULT_SETTINGS.profile;
  if (!SOUNDS.includes(s.sound)) s.sound = DEFAULT_SETTINGS.sound;
  if (!DURATIONS.some(([v]) => v === s.soundSecs)) s.soundSecs = DEFAULT_SETTINGS.soundSecs;
  s.phoneMode = s.phoneMode !== false;
  s.customName = typeof s.customName === "string" ? s.customName.slice(0, 120) : "";
  s.customStart = Number.isFinite(s.customStart) && s.customStart >= 0 ? s.customStart : 0;
  s.customLen = Number.isFinite(s.customLen) && s.customLen > 0 ? Math.min(s.customLen, CUSTOM_MAX_SECS) : 20;
  return s;
}

/** Gespeicherte Session prüfen (kaputt -> null). */
export function sanitizeSession(raw) {
  if (!raw || typeof raw !== "object") return null;
  const ok = ["start", "end", "plannedMin"].every((k) => Number.isFinite(raw[k])) && raw.end > raw.start;
  if (!ok) return null;
  return {
    start: raw.start,
    end: raw.end,
    plannedMin: raw.plannedMin,
    profile: raw.profile === "schneiden" ? "schneiden" : "lernen",
    pausedAt: Number.isFinite(raw.pausedAt) ? raw.pausedAt : null,
    pausedTotal: Number.isFinite(raw.pausedTotal) ? raw.pausedTotal : 0,
    pauses: Number.isFinite(raw.pauses) ? raw.pauses : 0,
    leaves: Array.isArray(raw.leaves) ? raw.leaves.filter((l) => l && Number.isFinite(l.at) && Number.isFinite(l.secs)) : [],
    leftAt: Number.isFinite(raw.leftAt) ? raw.leftAt : null,
  };
}
