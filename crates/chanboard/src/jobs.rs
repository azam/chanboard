use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::future::select;
use gpui_kit::{
  App, AppContext, AsyncApp, Context, Entity, EventEmitter, Subscription, Task, WeakEntity,
};
use kanichan::{AttrsExpr, BoardId, BoardTable, QueryExpr, ThreadField, ThreadId, ThreadTable};

use crate::app::Boards;
use crate::error::Error;
use crate::events::{BoardEvent, BoardSetEvent, JobsEvent, ThreadEvent};
use crate::session::Session;
use crate::types::{
  Board, BoardAttrs, BoardSet, DEFAULT_UPDATE_INTERVAL, PostAttrs, Thread, ThreadAttrs,
  update_interval,
};

/// A thread that was not found this many times in a row leaves the queue. A moved thread looks the
/// same as a missing one, so once is not enough.
const MAX_NOT_FOUND: u8 = 3;

#[derive(Debug, Clone)]
pub(crate) enum JobsStatus {
  Running,
  Paused,
}

#[derive(Debug, Clone, PartialOrd, Ord, PartialEq, Eq, Hash)]
pub(crate) enum Job {
  UpdateThreads(BoardId),
  UpdatePosts(ThreadId),
}

impl Job {
  #[inline(always)]
  fn board_set_id(&self) -> i64 {
    match self {
      Job::UpdateThreads(board_id) => board_id.board_set_id(),
      Job::UpdatePosts(thread_id) => thread_id.board_set_id(),
    }
  }

  /// Runs the job, then emits the updated event of what it refreshed. An unchanged board or
  /// thread emits nothing.
  async fn run(&self, session: &WeakEntity<Session>, cx: &mut AsyncApp) -> Result<(), Error> {
    let bcx = session.read_with(cx, |session, app| session.boards.read(app).clone())?;
    match self {
      Job::UpdateThreads(board_id) => {
        let board = Board::get(&bcx, board_id.board_set_id(), board_id.id())?
          .ok_or(kanichan::Error::BoardNotFound)?;
        println!("Jobs::run update_threads: {:?}", &board);
        let threads = board.update_threads::<ThreadAttrs, _, _>(&bcx).await?;
        if threads.is_none() {
          return Ok(());
        }
        let board_id = board_id.clone();
        session.update(cx, |session, cx| session.updated_board(board_id, cx))?;
      }
      Job::UpdatePosts(thread_id) => {
        let thread = Thread::get(
          &bcx,
          thread_id.board_set_id(),
          thread_id.board_id(),
          thread_id.id(),
        )?
        .ok_or(kanichan::Error::ThreadNotFound)?;
        println!("Jobs::run update_posts: {:?}", &thread);
        let posts = thread
          .update_posts::<BoardAttrs, PostAttrs, _, _>(&bcx)
          .await?;
        if posts.is_none() {
          return Ok(());
        }
        let thread_id = thread_id.clone();
        session.update(cx, |session, cx| {
          session.updated_thread(thread_id.clone(), cx);
          session.updated_posts(thread_id, cx);
        })?;
      }
    }
    Ok(())
  }
}

/// The running loop of one board set.
#[derive(Debug)]
struct BoardSetLoop {
  _task: Task<()>,
  /// Wakes the loop from its wait when the interval changed.
  interval_changed: UnboundedSender<()>,
}

/// Runs the scheduled jobs: one loop per board set, which runs one job, waits the
/// interval of the board set, and goes on with the next job.
/// The jobs are the boards and threads stored as scheduled. They are read again whenever the session
/// emits a board set, board or thread update.
#[derive(Debug)]
pub(crate) struct Jobs {
  session: WeakEntity<Session>,
  status: JobsStatus,
  /// The interval of each board set.
  update_intervals: HashMap<i64, Duration>,
  /// The queue of each board set that has jobs, next job first.
  jobs: HashMap<i64, VecDeque<Job>>,
  /// The loop of each board set that has jobs.
  loops: HashMap<i64, BoardSetLoop>,
  /// How many times in a row a thread was not found. Forgotten when the thread is updated, which
  /// includes scheduling it again.
  not_found: HashMap<ThreadId, u8>,
  _board_set_listener: Subscription,
  _board_listener: Subscription,
  _thread_listener: Subscription,
}

impl EventEmitter<JobsEvent> for Jobs {}

impl Jobs {
  pub(crate) fn new(session: &Entity<Session>, cx: &mut App) -> Entity<Self> {
    cx.new(|cx| {
      let _board_set_listener = cx.subscribe(
        session,
        |this: &mut Self, _, evt: &BoardSetEvent, cx| match evt {
          BoardSetEvent::Updated(_) | BoardSetEvent::Deleted(_) => this.sync(cx),
        },
      );
      let _board_listener = cx
        .subscribe(session, |this: &mut Self, _, BoardEvent::Updated(_), cx| {
          this.sync(cx)
        });
      let _thread_listener = cx.subscribe(
        session,
        |this: &mut Self, _, ThreadEvent::Updated(thread_id), cx| {
          this.not_found.remove(thread_id);
          this.sync(cx);
        },
      );
      let mut this = Self {
        session: session.downgrade(),
        status: JobsStatus::Running,
        update_intervals: HashMap::new(),
        jobs: HashMap::new(),
        loops: HashMap::new(),
        not_found: HashMap::new(),
        _board_set_listener,
        _board_listener,
        _thread_listener,
      };
      this.sync(cx);
      // Otherwise every launch would start with the same boards. The loops have not run yet.
      for queue in this.jobs.values_mut() {
        fastrand::shuffle(queue.make_contiguous());
      }
      this
    })
  }

  fn update_interval(&self, board_set_id: i64) -> Duration {
    self
      .update_intervals
      .get(&board_set_id)
      .copied()
      .unwrap_or(DEFAULT_UPDATE_INTERVAL)
  }

  /// Takes over the interval of every board set. A loop that is waiting measures its wait again.
  fn set_update_intervals(&mut self, update_intervals: HashMap<i64, Duration>) {
    let previous = std::mem::replace(&mut self.update_intervals, update_intervals);
    for (board_set_id, board_set_loop) in &self.loops {
      let before = previous
        .get(board_set_id)
        .copied()
        .unwrap_or(DEFAULT_UPDATE_INTERVAL);
      if before != self.update_interval(*board_set_id) {
        // The loop may have ended already.
        let _ = board_set_loop.interval_changed.unbounded_send(());
      }
    }
  }

  pub(crate) fn is_paused(&self) -> bool {
    matches!(self.status, JobsStatus::Paused)
  }

  fn is_scheduled(&self, job: &Job) -> bool {
    self
      .jobs
      .get(&job.board_set_id())
      .is_some_and(|jobs| jobs.contains(job))
  }

  fn is_given_up(&self, job: &Job) -> bool {
    match job {
      Job::UpdateThreads(_) => false,
      Job::UpdatePosts(thread_id) => self
        .not_found
        .get(thread_id)
        .is_some_and(|count| *count >= MAX_NOT_FOUND),
    }
  }

  /// Takes a thread that keeps being not found out of the queue.
  fn finished(&mut self, job: &Job, res: &Result<(), Error>) {
    let Job::UpdatePosts(thread_id) = job else {
      return;
    };
    match res {
      Ok(()) => {
        self.not_found.remove(thread_id);
      }
      Err(Error::Board(kanichan::Error::ThreadNotFound)) => {
        *self.not_found.entry(thread_id.clone()).or_default() += 1;
        if self.is_given_up(job) {
          eprintln!("Jobs: {job:?}: not found {MAX_NOT_FOUND} times, dropped");
          self.remove(job);
        }
      }
      // Says nothing about the thread, such as a failed connection.
      Err(_) => {}
    }
  }

  /// Brings the intervals and the jobs in line with what is stored.
  fn sync(&mut self, cx: &mut Context<Self>) {
    let stored = self.session.read_with(cx, |session, app| {
      let bcx = session.boards.read(app);
      Ok::<_, Error>((stored_intervals(bcx)?, scheduled_jobs(bcx)?))
    });
    let (update_intervals, scheduled) = match stored {
      Ok(Ok(stored)) => stored,
      Ok(Err(err)) => {
        eprintln!("Jobs: failed reading scheduled jobs: {err:#}");
        return;
      }
      // The session is gone.
      Err(_) => return,
    };
    self.set_update_intervals(update_intervals);
    let stale = self
      .jobs
      .values()
      .flatten()
      .filter(|job| !scheduled.contains(job))
      .cloned()
      .collect::<Vec<_>>();
    for job in &stale {
      self.remove(job);
    }
    for job in scheduled {
      if !self.is_scheduled(&job) && !self.is_given_up(&job) {
        self.add(job, cx);
      }
    }
  }

  fn add(&mut self, job: Job, cx: &mut Context<Self>) {
    let board_set_id = job.board_set_id();
    self.jobs.entry(board_set_id).or_default().push_back(job);
    self.start_loop(board_set_id, cx);
  }

  /// The loop of the board set stops by itself once the job is gone.
  fn remove(&mut self, job: &Job) {
    let board_set_id = job.board_set_id();
    if let Some(jobs) = self.jobs.get_mut(&board_set_id) {
      jobs.retain(|queued| queued != job);
      if jobs.is_empty() {
        self.jobs.remove(&board_set_id);
      }
    }
  }

  /// The loops keep waiting, but run no job until resumed.
  pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
    self.status = JobsStatus::Paused;
    cx.emit(JobsEvent::StatusChanged);
  }

  pub(crate) fn resume(&mut self, cx: &mut Context<Self>) {
    self.status = JobsStatus::Running;
    cx.emit(JobsEvent::StatusChanged);
  }

  fn start_loop(&mut self, board_set_id: i64, cx: &mut Context<Self>) {
    if self.loops.contains_key(&board_set_id) {
      return;
    }
    let (interval_changed, changes) = unbounded();
    let _task =
      cx.spawn(async move |this, cx| Self::run_loop(this, board_set_id, changes, cx).await);
    self.loops.insert(
      board_set_id,
      BoardSetLoop {
        _task,
        interval_changed,
      },
    );
  }

  /// The job whose turn it is in the board set, moved to the back of its queue.
  fn next_job(&mut self, board_set_id: i64) -> Option<Job> {
    let queue = self.jobs.get_mut(&board_set_id)?;
    let job = queue.pop_front()?;
    queue.push_back(job.clone());
    Some(job)
  }

  /// Runs one job of `board_set_id` per interval, in turn, until none is left.
  async fn run_loop(
    this: WeakEntity<Self>,
    board_set_id: i64,
    mut changes: UnboundedReceiver<()>,
    cx: &mut AsyncApp,
  ) {
    loop {
      let Ok((status, has_jobs, session)) = this.read_with(cx, |jobs, _| {
        (
          jobs.status.clone(),
          jobs.jobs.contains_key(&board_set_id),
          jobs.session.clone(),
        )
      }) else {
        return;
      };
      if !has_jobs {
        break;
      }
      // A paused queue keeps its order.
      if matches!(status, JobsStatus::Running)
        && let Ok(Some(job)) = this.update(cx, |jobs, _| jobs.next_job(board_set_id))
      {
        let res = job.run(&session, cx).await;
        if let Err(err) = &res {
          eprintln!("Jobs: {job:?}: {err:#}");
        }
        let _ = this.update(cx, |jobs, _| jobs.finished(&job, &res));
      }
      let started = cx.background_executor().now();
      loop {
        let Ok(interval) = this.read_with(cx, |jobs, _| jobs.update_interval(board_set_id)) else {
          return;
        };
        let waited = cx.background_executor().now().duration_since(started);
        let remaining = interval.saturating_sub(waited);
        if remaining.is_zero() {
          break;
        }
        select(cx.background_executor().timer(remaining), changes.next()).await;
      }
    }
    let _ = this.update(cx, |jobs, _| jobs.loops.remove(&board_set_id));
  }
}

fn stored_intervals(bcx: &Boards) -> Result<HashMap<i64, Duration>, Error> {
  Ok(
    BoardSet::query(bcx, None, None)?
      .iter()
      .map(|board_set| (board_set.id(), update_interval(board_set)))
      .collect(),
  )
}

/// A job for every scheduled board, and for every scheduled thread that is not archived.
fn scheduled_jobs(bcx: &Boards) -> Result<BTreeSet<Job>, Error> {
  let is_scheduled = AttrsExpr::key("is_scheduled")?.eq(true);
  let boards = Board::query(
    bcx,
    Some(&QueryExpr::<BoardTable>::attrs(is_scheduled.clone())),
    None,
  )?;
  let threads = Thread::query(
    bcx,
    Some(
      &QueryExpr::<ThreadTable>::attrs(is_scheduled)
        .and(QueryExpr::field(ThreadField::IsArchived).eq(false)),
    ),
    None,
  )?;
  Ok(
    boards
      .iter()
      .map(|board| Job::UpdateThreads(board.into()))
      .chain(threads.iter().map(|thread| Job::UpdatePosts(thread.into())))
      .collect(),
  )
}

#[cfg(test)]
mod tests {
  use std::cell::RefCell;
  use std::rc::Rc;

  use gpui_kit::TestAppContext;

  use super::*;
  use crate::types::MIN_UPDATE_INTERVAL;
  use crate::ui::boards::BoardsTree;

  const BOARD: (i64, i64) = (1, 1);
  const THREAD: (i64, i64, i64) = (1, 1, 1);

  #[test]
  fn jobs_are_running_by_default() {
    let cx = TestAppContext::single();
    let dir = tempfile::tempdir().expect("temp dir");
    cx.update(|app| {
      let session = app.new(|cx| Session::try_new(dir.path(), dir.path(), cx).expect("session"));
      let jobs = Jobs::new(&session, app);
      assert!(matches!(jobs.read(app).status, JobsStatus::Running));
    });
  }

  #[test]
  fn the_boards_tree_follows_the_schedule() {
    let mut cx = TestAppContext::single();
    let (_dir, session, _jobs) = fixture(&mut cx);
    let tree = cx.update(|app| BoardsTree::new(session.clone(), app));
    for scheduled in [true, false] {
      cx.update(|app| {
        session.update(app, |session, cx| {
          session
            .set_board_scheduled(BOARD.into(), scheduled, cx)
            .expect("board");
        });
      });
      cx.read(|app| assert_eq!(tree.read(app).shows_scheduled(&BOARD.into()), scheduled));
    }
  }

  /// A session with one stored thread. The jobs are paused so that none of them runs.
  fn fixture(cx: &mut TestAppContext) -> (tempfile::TempDir, Entity<Session>, Entity<Jobs>) {
    let dir = tempfile::tempdir().expect("temp dir");
    let (session, jobs) = cx.update(|app| {
      gpui_kit::init(app);
      let session = app.new(|cx| Session::try_new(dir.path(), dir.path(), cx).expect("session"));
      execute(
        &session,
        "INSERT OR IGNORE INTO board_sets (id, position, board_type, title)
          VALUES (1, 0, 'giko', 'set');
        INSERT OR IGNORE INTO boards (id, board_set_id, key, title) VALUES (1, 1, 'news', 'News');
        INSERT INTO threads (id, board_id, key, created_at, fetched_at)
          VALUES (1, 1, '100', 0, 0);",
        app,
      );
      let jobs = Jobs::new(&session, app);
      jobs.update(app, |jobs, cx| jobs.pause(cx));
      (session, jobs)
    });
    (dir, session, jobs)
  }

  fn execute(session: &Entity<Session>, sql: &str, app: &App) {
    let bcx = session.read(app).boards.read(app);
    bcx.connection().execute_batch(sql).expect("sql");
  }

  fn queued(jobs: &Entity<Jobs>, cx: &TestAppContext) -> Vec<Job> {
    cx.read(|app| jobs.read(app).jobs.values().flatten().cloned().collect())
  }

  #[test]
  fn jobs_follow_the_stored_schedule() {
    let mut cx = TestAppContext::single();
    let (_dir, session, jobs) = fixture(&mut cx);
    assert!(queued(&jobs, &cx).is_empty());

    let schedule = |cx: &mut TestAppContext, board: bool, thread: bool| {
      cx.update(|app| {
        session.update(app, |session, cx| {
          session
            .set_board_scheduled(BOARD.into(), board, cx)
            .expect("board");
          session
            .set_thread_scheduled(THREAD.into(), thread, cx)
            .expect("thread");
        });
      });
    };
    schedule(&mut cx, true, true);
    assert_eq!(
      queued(&jobs, &cx),
      [
        Job::UpdateThreads(BOARD.into()),
        Job::UpdatePosts(THREAD.into())
      ]
    );
    schedule(&mut cx, false, true);
    assert_eq!(queued(&jobs, &cx), [Job::UpdatePosts(THREAD.into())]);

    // A new runtime starts from what is stored.
    let restarted = cx.update(|app| {
      let restarted = Jobs::new(&session, app);
      restarted.update(app, |jobs, cx| jobs.pause(cx));
      restarted
    });
    assert_eq!(queued(&restarted, &cx), [Job::UpdatePosts(THREAD.into())]);
  }

  #[test]
  fn jobs_take_turns_one_at_a_time() {
    let mut cx = TestAppContext::single();
    let (_dir, _session, jobs) = fixture(&mut cx);
    let (first, second, other) = (
      Job::UpdateThreads(BOARD.into()),
      Job::UpdatePosts(THREAD.into()),
      Job::UpdateThreads((2, 9).into()),
    );
    cx.update(|app| {
      jobs.update(app, |jobs, cx| {
        for job in [&first, &second, &other] {
          jobs.add(job.clone(), cx);
        }
        assert_eq!(jobs.next_job(1).as_ref(), Some(&first));
        assert_eq!(jobs.next_job(1).as_ref(), Some(&second));
        assert_eq!(jobs.next_job(1).as_ref(), Some(&first));
        // Another board set has a queue of its own.
        assert_eq!(jobs.next_job(2).as_ref(), Some(&other));

        jobs.remove(&second);
        assert_eq!(jobs.next_job(1).as_ref(), Some(&first));
        jobs.remove(&first);
        assert_eq!(jobs.next_job(1), None);
      });
    });
  }

  #[test]
  fn the_interval_follows_the_board_set() {
    let mut cx = TestAppContext::single();
    let (_dir, session, jobs) = fixture(&mut cx);
    // Too short an interval is raised to the shortest allowed one.
    for (stored, expected) in [
      (Some(60_000), Duration::from_secs(60)),
      (Some(-5), MIN_UPDATE_INTERVAL),
      (None, DEFAULT_UPDATE_INTERVAL),
    ] {
      cx.update(|app| {
        session.update(app, |session, cx| {
          session
            .set_update_interval(1, stored, cx)
            .expect("interval");
        });
      });
      cx.read(|app| assert_eq!(jobs.read(app).update_interval(1), expected));
    }
  }

  #[test]
  fn listeners_see_the_new_status() {
    let mut cx = TestAppContext::single();
    let (_dir, _session, jobs) = fixture(&mut cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _subscription = cx.update(|app| {
      app.subscribe(&jobs, {
        let seen = seen.clone();
        move |jobs, JobsEvent::StatusChanged, app| {
          seen.borrow_mut().push(jobs.read(app).is_paused());
        }
      })
    });
    cx.update(|app| jobs.update(app, |jobs, cx| jobs.resume(cx)));
    cx.update(|app| jobs.update(app, |jobs, cx| jobs.pause(cx)));
    assert_eq!(*seen.borrow(), [false, true]);
  }

  #[test]
  fn one_job_runs_per_interval() {
    let mut cx = TestAppContext::single();
    let (_dir, _session, jobs) = fixture(&mut cx);
    // Neither board exists, so both jobs fail before they fetch anything.
    let (first, second) = (
      Job::UpdateThreads((1, 98).into()),
      Job::UpdateThreads((1, 99).into()),
    );
    let next = |cx: &TestAppContext| cx.read(|app| jobs.read(app).jobs[&1].front().cloned());
    let interval = |cx: &mut TestAppContext, secs: u64| {
      cx.update(|app| {
        jobs.update(app, |jobs, _| {
          jobs.set_update_intervals(HashMap::from([(1, Duration::from_secs(secs))]));
        });
      });
      cx.run_until_parked();
    };
    interval(&mut cx, 100);
    cx.update(|app| {
      jobs.update(app, |jobs, cx| {
        jobs.resume(cx);
        jobs.add(first.clone(), cx);
        jobs.add(second.clone(), cx);
      });
    });
    cx.run_until_parked();
    assert_eq!(next(&cx).as_ref(), Some(&second));
    cx.executor().advance_clock(Duration::from_secs(99));
    cx.run_until_parked();
    assert_eq!(next(&cx).as_ref(), Some(&second));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(next(&cx).as_ref(), Some(&first));

    // A change counts the time already waited.
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    interval(&mut cx, 20);
    assert_eq!(next(&cx).as_ref(), Some(&first));
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    assert_eq!(next(&cx).as_ref(), Some(&second));
  }

  #[test]
  fn a_deleted_board_set_leaves_the_queue() {
    let mut cx = TestAppContext::single();
    let (_dir, session, jobs) = fixture(&mut cx);
    cx.update(|app| {
      session.update(app, |session, cx| {
        session
          .set_board_scheduled(BOARD.into(), true, cx)
          .expect("board");
        session
          .set_thread_scheduled(THREAD.into(), true, cx)
          .expect("thread");
      });
    });
    assert_eq!(queued(&jobs, &cx).len(), 2);

    cx.update(|app| {
      session.update(app, |session, cx| {
        let boards = session.boards.read(cx).clone();
        BoardSet::get(&boards, 1)
          .expect("board set")
          .expect("board set")
          .delete(&boards)
          .expect("deleted");
        session.deleted_board_set(1, cx);
      });
    });
    assert!(queued(&jobs, &cx).is_empty());
  }

  #[test]
  fn a_thread_that_stays_missing_leaves_the_queue() {
    let mut cx = TestAppContext::single();
    let (_dir, session, jobs) = fixture(&mut cx);
    let job = Job::UpdatePosts(THREAD.into());
    let schedule = |cx: &mut TestAppContext, scheduled: bool| {
      cx.update(|app| {
        session.update(app, |session, cx| {
          session
            .set_thread_scheduled(THREAD.into(), scheduled, cx)
            .expect("thread");
        });
      });
    };
    let finish = |cx: &mut TestAppContext, res: Result<(), kanichan::Error>| {
      let res = res.map_err(Error::Board);
      cx.update(|app| jobs.update(app, |jobs, _| jobs.finished(&job, &res)));
    };
    let missing = || Err(kanichan::Error::ThreadNotFound);
    schedule(&mut cx, true);

    // A success starts the count again. Another error leaves it as it is.
    for res in [missing(), missing(), Ok(()), missing(), missing()] {
      finish(&mut cx, res);
    }
    finish(&mut cx, Err(kanichan::Error::Fetch("offline".to_string())));
    assert_eq!(queued(&jobs, &cx), std::slice::from_ref(&job));
    finish(&mut cx, missing());
    assert!(queued(&jobs, &cx).is_empty());

    // It is still stored as scheduled, but does not come back by itself.
    cx.update(|app| session.update(app, |session, cx| session.updated_board(BOARD.into(), cx)));
    assert!(queued(&jobs, &cx).is_empty());

    schedule(&mut cx, false);
    schedule(&mut cx, true);
    assert_eq!(queued(&jobs, &cx), std::slice::from_ref(&job));
  }

  #[test]
  fn an_archived_thread_leaves_the_queue() {
    let mut cx = TestAppContext::single();
    let (_dir, session, jobs) = fixture(&mut cx);
    cx.update(|app| {
      session.update(app, |session, cx| {
        session
          .set_thread_scheduled(THREAD.into(), true, cx)
          .expect("thread");
      });
    });
    assert_eq!(queued(&jobs, &cx), [Job::UpdatePosts(THREAD.into())]);

    cx.update(|app| {
      execute(
        &session,
        "UPDATE threads SET is_archived = 1 WHERE id = 1",
        app,
      );
      session.update(app, |session, cx| session.updated_thread(THREAD.into(), cx));
    });
    assert!(queued(&jobs, &cx).is_empty());
  }
}
