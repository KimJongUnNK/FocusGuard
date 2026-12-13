//! Entprellung der Einzelbild-Befunde: kurze Fehlerkennungen lösen keinen Alarm aus,
//! kurze Aussetzer beenden ihn nicht.

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Alarm beginnt
    Start,
    /// Alarm endet, Dauer in Sekunden
    End(f64),
}

pub struct Tracker {
    grace: f64,
    clear: f64,
    dropout: f64,
    pub violating: bool,
    candidate_since: Option<f64>,
    last_pos: Option<f64>,
    v_start: Option<f64>,
}

impl Tracker {
    pub fn new(grace: f64, clear: f64) -> Self {
        Tracker {
            grace,
            clear,
            dropout: 1.2,
            violating: false,
            candidate_since: None,
            last_pos: None,
            v_start: None,
        }
    }

    pub fn reset(&mut self) {
        self.violating = false;
        self.candidate_since = None;
        self.last_pos = None;
        self.v_start = None;
    }

    pub fn update(&mut self, positive: bool, now: f64) -> Option<Event> {
        if positive {
            self.last_pos = Some(now);
            let since = *self.candidate_since.get_or_insert(now);
            if !self.violating && now - since >= self.grace {
                self.violating = true;
                self.v_start = Some(since);
                return Some(Event::Start);
            }
        } else if self.violating {
            let last = self.last_pos.unwrap_or(now);
            if now - last >= self.clear {
                let dur = last - self.v_start.unwrap_or(last);
                self.violating = false;
                self.candidate_since = None;
                return Some(Event::End(dur.max(0.0)));
            }
        } else if let (Some(_), Some(last)) = (self.candidate_since, self.last_pos) {
            if now - last >= self.dropout {
                self.candidate_since = None; // Lücke zu lang: Kandidat verwerfen
            }
        }
        None
    }

    /// Beim Beenden: laufenden Verstoß abschließen.
    pub fn flush(&mut self) -> Option<Event> {
        let ev = if self.violating {
            let last = self.last_pos.unwrap_or(0.0);
            Some(Event::End((last - self.v_start.unwrap_or(last)).max(0.0)))
        } else {
            None
        };
        self.reset();
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &mut Tracker, seq: &[(f64, bool)]) -> Vec<(f64, Event)> {
        seq.iter()
            .filter_map(|&(ts, p)| t.update(p, ts).map(|e| (ts, e)))
            .collect()
    }

    #[test]
    fn needs_grace_period_and_ends_after_clear() {
        let mut t = Tracker::new(2.0, 1.5);
        let ev = run(
            &mut t,
            &[
                (0.0, true),
                (1.0, true),
                (1.9, true),
                (2.0, true),
                (3.0, true),
                (4.0, false),
                (4.4, false),
                (4.6, false),
            ],
        );
        assert_eq!(ev, vec![(2.0, Event::Start), (4.6, Event::End(3.0))]);
    }

    #[test]
    fn short_blip_never_alarms_and_gaps_reset_candidate() {
        let mut t = Tracker::new(2.0, 1.5);
        assert!(run(
            &mut t,
            &[
                (0.0, true),
                (0.5, true),
                (1.0, false),
                (1.5, false),
                (1.8, false),
                (2.2, true),
                (3.0, true)
            ]
        )
        .is_empty());
        assert!(!t.violating);
        // kurze Aussetzer unter dropout werden überbrückt
        let mut t = Tracker::new(2.0, 1.5);
        let ev = run(
            &mut t,
            &[(0.0, true), (0.5, false), (1.0, true), (2.0, true)],
        );
        assert_eq!(ev, vec![(2.0, Event::Start)]);
    }

    #[test]
    fn flush_closes_running_violation() {
        let mut t = Tracker::new(0.0, 1.0);
        assert_eq!(t.update(true, 10.0), Some(Event::Start));
        t.update(true, 15.0);
        assert_eq!(t.flush(), Some(Event::End(5.0)));
        assert_eq!(t.flush(), None);
    }
}
