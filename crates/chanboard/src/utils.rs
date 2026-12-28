use std::fmt::{Debug, Formatter};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::BackgroundExecutor;

use crate::error::Error;

type Exec = Box<dyn FnMut() -> Result<(), Error> + Send>;

/// Runs a function at most once per `interval`, on the background executor.
///
/// The first [`fire`](Self::fire) schedules a run one interval later. Calls made before that run
/// are covered by it. A scheduled run still happens after the last clone is dropped.
#[derive(Clone)]
pub(crate) struct ThrottledExecutor {
  interval: Duration,
  executor: BackgroundExecutor,
  next_run: Arc<Mutex<Option<Instant>>>,
  /// Locked before `next_run` is cleared and held for the whole run, so that a flush waits for a
  /// run in progress.
  exec: Arc<Mutex<Exec>>,
}

impl ThrottledExecutor {
  pub(crate) fn new(
    interval: Duration,
    executor: BackgroundExecutor,
    exec: impl FnMut() -> Result<(), Error> + Send + 'static,
  ) -> Self {
    Self {
      interval,
      executor,
      next_run: Arc::new(Mutex::new(None)),
      exec: Arc::new(Mutex::new(Box::new(exec))),
    }
  }

  /// Schedules a run one interval from now, unless one is already scheduled.
  pub(crate) fn fire(&self) {
    let mut next_run = self.next_run.lock().expect("next_run lock");
    if next_run.is_some() {
      return;
    }
    let at = self.executor.now() + self.interval;
    *next_run = Some(at);
    let this = self.clone();
    self
      .executor
      .spawn(async move {
        this.executor.timer(this.interval).await;
        // After a flush, `next_run` is empty or belongs to a later fire with its own timer.
        this.run_if(|next_run| next_run == at);
      })
      .detach();
  }

  /// Runs a scheduled run now, on the calling thread, and waits for one already in progress.
  pub(crate) fn flush(&self) {
    self.run_if(|_| true);
  }

  /// Runs the scheduled run if there is one and `due` accepts its time.
  fn run_if(&self, due: impl FnOnce(Instant) -> bool) {
    let mut exec = self.exec.lock().expect("exec lock");
    // Cleared before running, so that a fire during the run schedules another one.
    let scheduled = self
      .next_run
      .lock()
      .expect("next_run lock")
      .take_if(|next_run| due(*next_run));
    if scheduled.is_some()
      && let Err(err) = exec()
    {
      eprintln!("ThrottledExecutor: {err:#}");
    }
  }
}

impl Debug for ThrottledExecutor {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("ThrottledExecutor")
      .field("interval", &self.interval)
      .finish_non_exhaustive()
  }
}

pub(crate) fn move_dir_entries(src: &Path, dst: &Path) -> std::io::Result<()> {
  std::fs::create_dir_all(dst)?;

  for entry in std::fs::read_dir(src)? {
    let entry = entry?;
    let src_path = entry.path();
    let dst_path = dst.join(entry.file_name());
    let file_type = entry.file_type()?;

    // NOTE: not handling symlinks
    if file_type.is_dir() {
      move_dir_entries(&src_path, &dst_path)?;
      std::fs::remove_dir(&src_path)?;
    } else if file_type.is_file() {
      move_file(&src_path, &dst_path)?;
    }
  }

  Ok(())
}

fn move_file(src: &Path, dst: &Path) -> std::io::Result<()> {
  match std::fs::rename(src, dst) {
    Ok(()) => Ok(()),
    Err(err) if is_cross_device(&err) => {
      std::fs::copy(src, dst)?;
      std::fs::remove_file(src)?;
      Ok(())
    }
    Err(err) => Err(err),
  }
}

#[cfg(unix)]
fn is_cross_device(err: &std::io::Error) -> bool {
  // libc::EXDEV == 18
  // Linux/macOS without libc headers would not have this value
  err.raw_os_error() == Some(18)
}

#[cfg(windows)]
fn is_cross_device(err: &std::io::Error) -> bool {
  // ERROR_NOT_SAME_DEVICE
  err.raw_os_error() == Some(17)
}

#[cfg(not(any(unix, windows)))]
fn is_cross_device(_err: &std::io::Error) -> bool {
  false
}

#[cfg(test)]
mod tests {
  use std::sync::atomic::{AtomicUsize, Ordering};

  use gpui_kit::TestAppContext;

  use super::*;

  const INTERVAL: Duration = Duration::from_secs(2);

  fn fixture() -> (TestAppContext, ThrottledExecutor, Arc<AtomicUsize>) {
    let cx = TestAppContext::single();
    let runs = Arc::new(AtomicUsize::new(0));
    let throttled = ThrottledExecutor::new(INTERVAL, cx.executor(), {
      let runs = runs.clone();
      move || {
        runs.fetch_add(1, Ordering::SeqCst);
        Ok(())
      }
    });
    (cx, throttled, runs)
  }

  fn advance(cx: &TestAppContext, duration: Duration) {
    cx.run_until_parked();
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
  }

  #[test]
  fn fires_within_an_interval_run_once_at_its_end() {
    let (cx, throttled, runs) = fixture();
    throttled.fire();
    advance(&cx, INTERVAL / 2);
    assert_eq!(runs.load(Ordering::SeqCst), 0);

    // Does not push the run back.
    throttled.fire();
    advance(&cx, INTERVAL / 2);
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    advance(&cx, INTERVAL * 2);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
  }

  #[test]
  fn a_fire_after_a_run_schedules_another() {
    let (cx, throttled, runs) = fixture();
    for expected in 1..=3 {
      throttled.fire();
      advance(&cx, INTERVAL);
      assert_eq!(runs.load(Ordering::SeqCst), expected);
    }
  }

  #[test]
  fn flush_runs_only_what_is_scheduled() {
    let (cx, throttled, runs) = fixture();
    throttled.flush();
    assert_eq!(runs.load(Ordering::SeqCst), 0);

    throttled.fire();
    advance(&cx, INTERVAL / 2);
    throttled.flush();
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // The new run waits a full interval, not the rest of the flushed one.
    throttled.fire();
    advance(&cx, INTERVAL / 2);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    advance(&cx, INTERVAL / 2);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
  }
}
