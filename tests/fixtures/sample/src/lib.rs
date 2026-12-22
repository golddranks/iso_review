//! Sample crate docs.
//!
//! Used to smoke-test the input generator.

mod config;
pub mod worker;

use config::Config;

/// Runs the sample job.
///
/// Returns the number of steps completed.
pub fn run(config: &Config, worker: &mut worker::Worker) -> Result<usize, String> {
    let mut total = 0;
    for step in 0..config.steps {
        total += worker.do_step(step)?;
    }
    let limit = DEFAULT_LIMIT;
    Ok(total.min(limit))
}

/// Default upper bound on the number of steps.
pub const DEFAULT_LIMIT: usize = 100;

/// Outer doc on a module item.
pub mod inline {
    //! Inline module docs. Second line.

    /// Doubles a value.
    pub fn double(value: usize) -> usize {
        value * 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        assert_eq!(DEFAULT_LIMIT, 100);
    }
}
