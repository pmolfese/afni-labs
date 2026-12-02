//! Visible job lifecycle and bounded live console, retained after completion.
use std::time::Instant;
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Status {
    #[default]
    Idle,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Invalidated,
}
#[derive(Default)]
pub struct Job {
    pub open: bool,
    pub title: String,
    pub status: Status,
    pub stage: String,
    pub console: String,
    started: Option<Instant>,
    elapsed: Option<f64>,
}
impl Job {
    pub fn start(&mut self, title: String) {
        *self = Self {
            open: true,
            title,
            status: Status::Running,
            stage: "Starting worker".into(),
            started: Some(Instant::now()),
            ..Default::default()
        };
        self.append("Starting alignment job\n");
    }
    pub fn append(&mut self, text: &str) {
        self.console.push_str(text);
        const LIMIT: usize = 256 * 1024;
        if self.console.len() > LIMIT {
            let mut start = self.console.len() - LIMIT;
            while !self.console.is_char_boundary(start) {
                start += 1;
            }
            self.console.drain(..start);
        }
    }
    pub fn progress(&mut self, stage: &str) {
        self.stage = stage.into();
        self.append(&format!("\n[{:.1}s] {stage}\n", self.seconds()));
    }
    pub fn finish(&mut self, status: Status, message: &str) {
        self.elapsed = Some(self.seconds());
        self.status = status;
        self.progress(message);
        self.stage = message.lines().next().unwrap_or(message).into();
        // Even an immediate failure must be visible, not a disappearing spinner.
        self.open = true;
    }
    pub fn seconds(&self) -> f64 {
        self.elapsed
            .unwrap_or_else(|| self.started.map_or(0., |s| s.elapsed().as_secs_f64()))
    }
    pub fn label(&self) -> &'static str {
        match self.status {
            Status::Idle => "Not started",
            Status::Running => "Running",
            Status::Succeeded => "Completed",
            Status::Failed => "Failed",
            Status::Cancelled => "Cancelled",
            Status::Invalidated => "Result invalidated",
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_failure_stays_open_and_console_is_bounded_utf8() {
        let mut job = Job::default();
        job.start("Evaluate".into());
        job.open = false;
        job.append(&"é".repeat(200_000));
        assert!(job.console.len() <= 256 * 1024);
        job.finish(Status::Failed, "No overlap");
        assert!(job.open);
        assert_eq!(job.status, Status::Failed);
        assert!(job.console.ends_with("No overlap\n"));
        let elapsed = job.seconds();
        assert_eq!(job.seconds(), elapsed);
    }
}
