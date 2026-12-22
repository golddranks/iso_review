//! Background worker used by the sample job.

use crate::config::Config;

/// Stateful worker that increments a counter per step.
pub struct Worker {
    /// Number of completed steps.
    completed: usize,
}

/// Errors returned by worker operations.
#[derive(Debug)]
pub enum WorkerError {
    /// The step index was already processed.
    Duplicate,
}

impl Worker {
    /// Creates an idle worker for the given config.
    pub fn new(config: &Config) -> Self {
        let _ = config.steps();
        Self { completed: 0 }
    }

    /// Processes one step and returns how many steps are complete.
    pub fn do_step(&mut self, _step: usize) -> Result<usize, String> {
        self.completed += 1;
        Ok(self.completed)
    }
}

/// Internal trait for reporting progress.
pub trait Reporter {
    /// Emits one progress message.
    fn report(&self, completed: usize);

    /// Emits a final summary using the default message.
    fn finish(&self, completed: usize) {
        self.report(completed);
    }
}
