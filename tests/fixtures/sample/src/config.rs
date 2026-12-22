//! Configuration values for the sample job.

/// Settings passed to [`crate::run`].
pub struct Config {
    /// How many steps the job performs.
    pub steps: usize,
    /// Label attached to diagnostics.
    pub name: String,
}

impl Config {
    /// Creates a config with the given step count.
    pub fn new(steps: usize) -> Self {
        Self {
            steps,
            name: String::from("default"),
        }
    }

    /// Returns the configured step count.
    pub fn steps(&self) -> usize {
        self.steps
    }
}
