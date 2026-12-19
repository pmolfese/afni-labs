//! In-memory score history for the current input pair; independent of pose undo.
use super::{
    refinement::{Outcome, Settings},
    session::Pose,
};

pub const LIMIT: usize = 128;
#[derive(Default)]
pub struct History {
    pub entries: Vec<Entry>,
    next_id: u64,
}
/// Frozen poses make browsing non-destructive, even if history grows or is capped.
pub struct Comparison {
    pub id: u64,
    pub before: bool,
    pub label: String,
    pub selected: Pose,
    pub current: glam::DMat4,
    pub show_current: bool,
}
pub struct Entry {
    pub id: u64,
    pub evaluation: bool,
    pub settings: Settings,
    pub version: String,
    pub seed: Pose,
    pub pose: Pose,
    pub before_cost: f64,
    pub cost: f64,
    pub before_overlap: f64,
    pub overlap: f64,
    pub elapsed: f64,
    pub previous: Option<(u64, f64)>,
}
fn comparable(a: &Settings, b: &Settings) -> bool {
    a.backend == b.backend
        && a.metric == b.metric
        && a.resolution_mm == b.resolution_mm
        && a.cutoff == b.cutoff
}
impl History {
    pub fn record(&mut self, result: &Outcome) {
        let previous = if result.evaluate_only {
            self.entries
                .iter()
                .rev()
                .find(|e| {
                    e.evaluation
                        && comparable(&e.settings, &result.settings)
                        && e.version == result.version
                })
                .map(|e| (e.id, e.cost))
        } else {
            None
        };
        self.next_id += 1;
        self.entries.push(Entry {
            id: self.next_id,
            evaluation: result.evaluate_only,
            settings: result.settings.clone(),
            version: result.version.clone(),
            seed: result.seed,
            pose: result.pose,
            before_cost: result.seed_cost,
            cost: result.candidate_cost,
            before_overlap: result.seed_overlap,
            overlap: result.candidate_overlap,
            elapsed: result.elapsed,
            previous,
        });
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
    }
}
impl Entry {
    /// Refinement compares its paired scores; evaluations compare only to evaluations.
    pub fn delta(&self) -> Option<f64> {
        if self.evaluation {
            self.previous.map(|(_, cost)| self.cost - cost)
        } else {
            Some(self.cost - self.before_cost)
        }
    }
    pub fn trend(&self) -> &'static str {
        match self.delta() {
            None => "Baseline",
            Some(delta) if delta.abs() <= 1e-6 => "Unchanged cost",
            Some(delta) if delta < 0.0 => "Better cost",
            Some(_) => "Worse cost",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alignment::{
        refinement::{Backend, Metric},
        session::{Session, tests::candidate},
    };
    #[test]
    fn comparisons_follow_matching_evaluations_and_keep_trials_separate() {
        let mut history = History::default();
        let mut r = candidate(&Session::default());
        r.evaluate_only = true;
        r.candidate_cost = 2.;
        history.record(&r);
        assert_eq!(history.entries[0].trend(), "Baseline");
        r.candidate_cost = 1.;
        history.record(&r);
        assert_eq!(history.entries[1].previous, Some((1, 2.)));
        assert_eq!(history.entries[1].trend(), "Better cost");
        r.evaluate_only = false;
        r.seed_cost = 1.;
        r.candidate_cost = 0.5;
        history.record(&r);
        assert_eq!(history.entries[2].delta(), Some(-0.5));
        r.evaluate_only = true;
        r.candidate_cost = 1.5;
        history.record(&r);
        assert_eq!(history.entries[3].previous, Some((2, 1.)));
        assert_eq!(history.entries[3].trend(), "Worse cost");
        // Advisory controls do not change the evaluated metric or its comparability.
        r.settings.min_overlap = 0.9;
        r.settings.max_overlap_loss = 0.3;
        history.record(&r);
        assert_eq!(history.entries.last().unwrap().previous, Some((4, 1.5)));
        let settings = r.settings.clone();
        for change in 0..5 {
            r.settings = settings.clone();
            r.version = "AFNI test".into();
            match change {
                0 => r.settings.metric = Metric::Mi,
                1 => r.settings.backend = Backend::Native,
                2 => r.settings.resolution_mm = 1.,
                3 => r.settings.cutoff = 0.3,
                _ => r.version = "different version".into(),
            }
            history.record(&r);
            assert_eq!(history.entries.last().unwrap().trend(), "Baseline");
        }
        for _ in 0..LIMIT {
            history.record(&r);
        }
        assert_eq!(history.entries.len(), LIMIT);
        assert!(history.entries.last().unwrap().id > LIMIT as u64);
    }
}
