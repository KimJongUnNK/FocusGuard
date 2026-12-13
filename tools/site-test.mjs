// Tests für die Web-Version (site/app/logic.js). Gleiche Fälle wie die Rust-Tests der App.
// node --test tools/site-test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import * as L from "../site/app/logic.js";

test("Zeit anzeigen", () => {
  assert.equal(L.fmtClock(754), "12:34");
  assert.equal(L.fmtClock(3754), "1:02:34");
  assert.equal(L.fmtClock(0.2), "00:01");
  assert.equal(L.fmtClock(-3), "00:00");
  assert.equal(L.fmtClock(86400), "24:00:00");
  assert.equal(L.fmtMinutes(45), "45 min");
  assert.equal(L.fmtMinutes(90), "1 h 30");
  assert.equal(L.fmtMinutes(120), "2 h");
  assert.equal(L.fmtChip(90), "1h30");
  assert.equal(L.fmtChip(60), "1h");
  assert.equal(L.fmtChip(25), "25");
});

test("Schritte im 5er-Raster, bis 24 h", () => {
  assert.equal(L.stepMinutes(45, true), 50);
  assert.equal(L.stepMinutes(45, false), 40);
  assert.equal(L.stepMinutes(52, true), 55);
  assert.equal(L.stepMinutes(52, false), 50);
  assert.equal(L.stepMinutes(3, false), 1);
  assert.equal(L.stepMinutes(1, true), 5);
  assert.equal(L.stepMinutes(480, true), 485);
  assert.equal(L.stepMinutes(1440, true), 1440);
});

test("eigene Zeiten eintippen", () => {
  const ok = [
    ["50", 50], ["50 min", 50], ["50min", 50], ["90m", 90], ["1:15", 75], ["0:45", 45], ["1h", 60],
    ["1h30", 90], ["1 h 30", 90], ["1h 30min", 90], ["1,5 h", 90], ["1.5h", 90], ["2 std 10", 130],
    ["2 Stunden", 120], ["8h", 480], ["  25  ", 25], ["1 stunde 5 minuten", 65], ["12h", 720], ["24h", 1440], ["23:59", 1439],
  ];
  for (const [t, m] of ok) assert.equal(L.parseMinutes(t), m, t);
  for (const t of ["", "0", "1441", "25h", "24h 1", "abc", "1:75", "1:", ":30", "-5", "1,5", "h", "1h30h", "1.5.2h", "1h 2,5", "12:345"]) {
    assert.equal(L.parseMinutes(t), null, t);
  }
});

test("Session: Timer, Pause, Handy-Modus, Ende", () => {
  const t0 = 2_000_000;
  let s = L.startSession(t0, 10, "lernen");
  assert.equal(L.remaining(s, t0 + 60), 540);
  assert.ok(!L.expired(s, t0 + 599) && L.expired(s, t0 + 600));
  // Pause: Timer steht
  s = L.pause(s, t0 + 120);
  assert.equal(L.remaining(s, t0 + 500), 480);
  assert.equal(L.pauseLeft(s, t0 + 120 + 60), 840);
  assert.ok(!L.expired(s, t0 + 2000), "in der Pause läuft nichts ab");
  s = L.resume(s, t0 + 420); // 5 Min. Pause
  assert.equal(s.end, t0 + 900);
  assert.equal(s.pausedTotal, 300);
  // Pause länger als 15 Min. zählt nur 15
  let p = L.pause(L.startSession(t0, 10, "lernen"), t0);
  p = L.resume(p, t0 + 3600);
  assert.equal(p.pausedTotal, L.MAX_PAUSE_SECS);
  // Handy-Modus: raus und zurück
  s = L.leave(s, t0 + 500);
  let r = L.back(s, t0 + 520);
  assert.equal(r.secs, 20);
  s = r.s;
  assert.equal(s.leaves.length, 1);
  // kurzes Wischen (< 3 s) zählt nicht
  r = L.back(L.leave(s, t0 + 600), t0 + 601);
  assert.equal(r.secs, 0);
  s = r.s;
  assert.equal(s.leaves.length, 1);
  // "War nur der Bildschirm": letzter Ausflug wird zurückgenommen
  const r2 = L.back(L.leave(s, t0 + 700), t0 + 760);
  assert.equal(r2.s.leaves.length, 2);
  assert.equal(L.unleave(r2.s).leaves.length, 1);
  assert.equal(L.unleave(L.startSession(t0, 5, "lernen")).leaves.length, 0);
  // in der Pause zählt Verlassen nicht
  const sp = L.pause(s, t0 + 610);
  assert.equal(L.leave(sp, t0 + 611).leftAt, null);
  // Ende per Timer
  const rec = L.finish(s, t0 + 2000, "timer");
  assert.equal(rec.end, t0 + 900);
  assert.equal(Math.round(L.focusMin(rec)), 10);
  assert.equal(rec.leaves, 1);
  assert.match(L.finishText(rec, "Lernen", 3, true), /^10 Min\. Lernen geschafft\. 1 Mal aus der App raus\. 3 Tage in Folge!$/);
  assert.equal(L.finishText(rec, "Lernen", 1, false), "10 Min. Lernen geschafft.");
  // Notausstieg
  const e = L.finish(L.startSession(t0, 60, "schneiden"), t0 + 600, "emergency", "Notfall");
  assert.equal(e.endedBy, "emergency");
  assert.equal(L.focusMin(e), 10);
});

test("Statistik: Woche, Serie, Wochentage", () => {
  const off = 3600;
  const now = 20_000 * 86400 + 12 * 3600; // ein Mittag
  const day = 86400;
  const rec = (start, min, by = "timer", profile = "lernen", leaves = 0) => ({ start, end: start + min * 60, paused: 0, endedBy: by, profile, leaves });
  const recs = [rec(now - 3600, 30), rec(now - day, 10, "timer", "schneiden", 2), rec(now - 2 * day, 4), rec(now - 8 * day, 60, "emergency")];
  const o = L.overview(recs, now, off);
  assert.equal(o.weekMin, 44);
  assert.equal(o.sessionsWeek, 3);
  assert.equal(o.cutMinWeek, 10);
  assert.equal(o.leavesWeek, 2);
  assert.equal(o.streak, 2, "4 Min. vorgestern reichen nicht für die Serie");
  assert.equal(o.days.length, 7);
  assert.ok(o.days[6].today && o.days[6].minutes === 30);
  assert.equal(o.totalSessions, 4);
  // 1.1.1970 war ein Donnerstag
  assert.equal(L.overview([], 12 * 3600, 0).days[6].label, "Do");
});

test("Notausstieg-Regeln", () => {
  assert.ok(!L.reasonOk("kurz"));
  assert.ok(L.reasonOk("Familie braucht mich jetzt"));
  assert.ok(L.phraseOk(" ich breche meinen fokus ab "));
  assert.ok(!L.phraseOk("ich breche ab"));
});

test("Fertig-Töne: hörbar, nicht übersteuert, enden leise", () => {
  for (const name of L.SOUNDS) {
    const s = L.soundSamples(name);
    if (name === "aus" || name === "eigen") {
      assert.equal(s, null, "kommt nicht aus der Synthese");
      continue;
    }
    const secs = s.length / L.RATE;
    assert.ok(secs >= 0.5 && secs <= 3.5, `${name}: ${secs}`);
    let peak = 0;
    for (const v of s) peak = Math.max(peak, Math.abs(v));
    assert.ok(peak > 0.27 && peak <= 1, `${name}: ${peak}`);
    assert.ok(Math.abs(s[s.length - 1]) < 0.05, `${name} endet leise`);
  }
});

test("Ausschnitt des eigenen Tons", () => {
  assert.deepEqual(L.clampClip(60, 55, 20), [40, 20], "über das Ende: zurückgeschoben");
  assert.deepEqual(L.clampClip(12, 3, 30), [0, 12], "länger als die Datei: ganze Datei");
  assert.deepEqual(L.clampClip(60, -5, 10), [0, 10]);
  // 8 s leise, 20 s laut, 30 s mittel: Vorschlag startet im lauten Teil
  const rate = 1000;
  const s = new Float32Array(58 * rate);
  for (let i = 0; i < s.length; i++) {
    const t = i / rate;
    const amp = t < 8 ? 0.15 : t < 28 ? 0.9 : 0.3;
    s[i] = amp * Math.sin(2 * Math.PI * 50 * t);
  }
  assert.equal(L.loudestStart(s, rate, 20), 8);
  assert.equal(L.loudestStart(s, rate, 100), 0);
  const p = L.peaksOf(s, 58);
  assert.equal(p.length, 58);
  assert.ok(Math.abs(p[10] - 1) < 0.01 && p[2] < 0.2);
});

test("Gespeichertes wird geprüft", () => {
  assert.deepEqual(L.sanitizeSettings(null), L.DEFAULT_SETTINGS);
  const s = L.sanitizeSettings({ minutes: 99999, profile: "x", sound: "laut", soundSecs: 7, phoneMode: false });
  assert.equal(s.minutes, 1440);
  assert.equal(s.profile, "lernen");
  assert.equal(s.sound, "pling");
  assert.equal(s.soundSecs, 0);
  assert.equal(s.phoneMode, false);
  assert.equal(L.sanitizeSettings({ customStart: -3, customLen: 999 }).customStart, 0);
  assert.equal(L.sanitizeSettings({ customLen: 999 }).customLen, 120);
  assert.equal(L.sanitizeSettings({ customLen: 90 }).customLen, 90);
  assert.equal(L.clipLabel(20), "20 s");
  assert.equal(L.clipLabel(120), "2 Min.");
  assert.equal(L.sanitizeSession({ start: 5, end: 1 }), null);
  assert.equal(L.sanitizeSession("kaputt"), null);
  const ok = L.sanitizeSession({ start: 1, end: 601, plannedMin: 10, leaves: [{ at: 2, secs: 5 }, "x"] });
  assert.equal(ok.leaves.length, 1);
  assert.equal(ok.profile, "lernen");
});
