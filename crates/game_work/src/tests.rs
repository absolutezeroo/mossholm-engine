use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::{Context, Wake};
use std::thread;

use super::*;

/// Counts how often it was called.
#[derive(Default)]
struct Bell(AtomicUsize);

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A task polled by hand.
struct Task {
    work: std::pin::Pin<Box<dyn Future<Output = ()>>>,
    bell: Arc<Bell>,
}

impl Task {
    fn new(work: impl Future<Output = ()> + 'static) -> Self {
        Self {
            work: Box::pin(work),
            bell: Arc::default(),
        }
    }

    /// Runs it once; true when it ended.
    fn poll(&mut self) -> bool {
        let waker = Waker::from(Arc::clone(&self.bell));
        self.work
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_ready()
    }

    fn rung(&self) -> usize {
        self.bell.0.load(Ordering::SeqCst)
    }
}

/// Work that answers `Pending` until `open`, then ends; `ran` counts its turns.
fn gate(open: &Rc<Cell<bool>>, ran: &Rc<Cell<usize>>) -> impl Future<Output = ()> + use<> {
    let (open, ran) = (Rc::clone(open), Rc::clone(ran));
    poll_fn(move |_| {
        ran.set(ran.get() + 1);
        if open.get() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
}

fn taken(places: &Places) -> usize {
    places.lock().taken
}

#[test]
fn half_of_the_machine_and_never_none() {
    assert_eq!(
        [0, 1, 2, 4, 8, 16, 32].map(Places::automatic),
        [1, 1, 1, 2, 4, 8, 16]
    );
    assert_eq!(Places::new(0).most(), 1);
}

#[test]
fn a_task_without_a_place_is_not_run_and_is_woken_when_one_is_free() {
    let places = Arc::new(Places::new(1));
    let held = places.take();
    let mut task = Task::new(places.run(Kind::Meshes, 1, async {}));
    assert!(!task.poll());
    assert_eq!(task.rung(), 0);
    drop(held);
    assert_eq!(task.rung(), 1);
    // The place is kept for it: another that comes first does not take it.
    let mut late = Task::new(places.run(Kind::Meshes, 1, async {}));
    assert!(!late.poll());
    assert!(task.poll());
    assert_eq!(late.rung(), 1);
    assert!(late.poll());
    assert_eq!(taken(&places), 0);
}

#[test]
fn a_task_that_waits_for_an_answer_holds_no_place() {
    let places = Arc::new(Places::new(1));
    let (open, ran) = (Rc::new(Cell::new(false)), Rc::default());
    let mut asks = Task::new(places.run(Kind::Chunks, 1, gate(&open, &ran)));
    assert!(!asks.poll());
    assert_eq!((ran.get(), taken(&places)), (1, 0));
    assert!(Task::new(places.run(Kind::Chunks, 1, async {})).poll());
    open.set(true);
    assert!(asks.poll());
    assert_eq!((ran.get(), taken(&places)), (2, 0));
}

#[test]
fn a_task_given_up_leaves_its_place_to_the_next() {
    let places = Arc::new(Places::new(1));
    let held = places.take();
    let mut tasks = [(); 3].map(|()| Task::new(places.run(Kind::Meshes, 1, async {})));
    for task in &mut tasks {
        assert!(!task.poll());
    }
    let [first, second, mut third] = tasks;
    // One while it waits, one once it was given the place it never ran in.
    drop(second);
    drop(held);
    assert_eq!((first.rung(), third.rung()), (1, 0));
    drop(first);
    assert_eq!(third.rung(), 1);
    assert!(third.poll());
    let state = places.lock();
    assert_eq!(state.taken, 0);
    assert!(state.given.is_empty());
    assert!(
        state
            .lines
            .iter()
            .all(|line| line.waiting.is_empty() && line.running == 0)
    );
}

#[test]
fn a_kind_is_given_no_more_places_than_it_has_threads() {
    let places = Arc::new(Places::new(2));
    let held = [places.take(), places.take()];
    let new = |kind| Task::new(places.run(kind, 1, async {}));
    let mut tasks = [new(Kind::Meshes), new(Kind::Meshes), new(Kind::FarTiles)];
    for task in &mut tasks {
        assert!(!task.poll());
    }
    drop(held);
    assert_eq!(tasks.each_ref().map(Task::rung), [1, 0, 1]);
}

#[test]
fn work_that_does_not_ask_takes_from_the_others() {
    let places = Arc::new(Places::new(2));
    let light = [(); 3].map(|()| places.take());
    let mut task = Task::new(places.run(Kind::Meshes, 1, async {}));
    assert!(!task.poll());
    let [a, b, c] = light;
    drop(a);
    assert_eq!(task.rung(), 0, "two of them are still at work");
    drop(b);
    assert_eq!(task.rung(), 1);
    drop(c);
    assert!(task.poll());
}

#[test]
fn a_task_that_panics_gives_its_place_back() {
    let places = Arc::new(Places::new(1));
    let mut task = Task::new(places.run(Kind::Meshes, 1, async { panic!("expected") }));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task.poll()));
    assert!(result.is_err());
    assert_eq!(taken(&places), 0);
}

/// Every kind always asks for more, on one place: each gets its share of the time, and a kind that
/// comes back after a calm moment takes no more than that for long.
#[test]
fn each_kind_gets_its_share_of_a_single_place() {
    let mut state = State::default();
    let mut had = [Duration::ZERO; Kind::ALL.len()];
    // A far tile lasts longer than a mesh.
    let lasts = [3, 1, 4, 20, 2].map(Duration::from_millis);
    let mut turns = |state: &mut State, kinds: &[Kind], turns: usize| {
        for _ in 0..turns {
            for &kind in kinds {
                while state.line(kind).waiting.len() < 2 {
                    state.next += 1;
                    let task = state.next;
                    assert!(state.wait(kind, task, Waker::noop().clone()).is_none());
                }
            }
            assert_eq!(state.give(1).len(), 1);
            let (_, counted) = state.given.pop_first().unwrap();
            let kind = Kind::ALL
                .into_iter()
                .find(|&kind| state.line(kind).running == 1)
                .unwrap();
            state.end(kind, counted, Some(lasts[kind as usize]));
            had[kind as usize] += lasts[kind as usize];
        }
        std::mem::take(&mut had).map(|time| time.as_secs_f64())
    };
    let share = |had: [f64; Kind::ALL.len()]| had.map(|time| time / had.iter().sum::<f64>());

    let [meshes, chunks, far_meshes, far_tiles, ways] =
        share(turns(&mut state, &Kind::ALL, 20_000));
    assert!((meshes - 4.0 / 12.0).abs() < 0.02, "{meshes}");
    assert!((chunks - 3.0 / 12.0).abs() < 0.02, "{chunks}");
    assert!((far_meshes - 1.0 / 12.0).abs() < 0.02, "{far_meshes}");
    assert!((far_tiles - 1.0 / 12.0).abs() < 0.02, "{far_tiles}");
    assert!((ways - 3.0 / 12.0).abs() < 0.02, "{ways}");

    // The meshes alone for a long time, then the far tiles come back.
    for kind in [Kind::Chunks, Kind::FarMeshes, Kind::FarTiles, Kind::Ways] {
        state.line(kind).waiting.clear();
    }
    turns(&mut state, &[Kind::Meshes], 5_000);
    let after = share(turns(&mut state, &[Kind::Meshes, Kind::FarTiles], 200));
    assert!((after[3] - 1.0 / 5.0).abs() < 0.05, "{after:?}");
}

/// Real threads, more than the places, tasks that stop half way and tasks given up: never more at
/// once than there are places, and every task kept ends.
#[test]
fn many_threads_never_pass_the_places_and_lose_no_task() {
    const PLACES: usize = 3;
    const TASKS: usize = 2_000;

    /// A pool of threads: a task that is woken goes back to its queue.
    struct Woken {
        task: Mutex<Option<std::pin::Pin<Box<dyn Future<Output = ()> + Send>>>>,
        queue: mpsc::Sender<Arc<Woken>>,
    }
    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            let queue = self.queue.clone();
            // Nobody listens once the test is over.
            let _ = queue.send(self);
        }
    }

    let places = Arc::new(Places::new(PLACES));
    let (inside, worst, ended) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let pools: Vec<_> = Kind::ALL
        .into_iter()
        .map(|kind| {
            let (queue, tasks) = mpsc::channel::<Arc<Woken>>();
            let tasks = Arc::new(Mutex::new(tasks));
            let threads: Vec<_> = (0..2)
                .map(|_| {
                    let tasks = Arc::clone(&tasks);
                    thread::spawn(move || {
                        loop {
                            let next = tasks
                                .lock()
                                .unwrap()
                                .recv_timeout(Duration::from_millis(500));
                            let Ok(woken) = next else { return };
                            let waker = Waker::from(Arc::clone(&woken));
                            let mut task = woken.task.lock().unwrap();
                            if let Some(work) = task.as_mut()
                                && work
                                    .as_mut()
                                    .poll(&mut Context::from_waker(&waker))
                                    .is_ready()
                            {
                                *task = None;
                            }
                        }
                    })
                })
                .collect();
            for number in 0..TASKS {
                let (inside, worst, done) =
                    (Arc::clone(&inside), Arc::clone(&worst), Arc::clone(&ended));
                let mut asked = false;
                let work = poll_fn(move |context| {
                    let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                    worst.fetch_max(now, Ordering::SeqCst);
                    std::hint::black_box((0..500_u32).sum::<u32>());
                    inside.fetch_sub(1, Ordering::SeqCst);
                    if number % 3 == 0 && !asked {
                        asked = true;
                        context.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    done.fetch_add(1, Ordering::SeqCst);
                    Poll::Ready(())
                });
                let woken = Arc::new(Woken {
                    task: Mutex::new(Some(Box::pin(places.run(kind, 2, work)))),
                    queue: queue.clone(),
                });
                queue.send(Arc::clone(&woken)).unwrap();
                if number % 50 == 0 {
                    // Given up, wherever it is by now: it may have ended already.
                    let given_up = woken.task.lock().unwrap().take();
                    if given_up.is_some() {
                        ended.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            threads
        })
        .collect();
    for thread in pools.into_iter().flatten() {
        thread.join().unwrap();
    }
    assert_eq!(ended.load(Ordering::SeqCst), TASKS * Kind::ALL.len());
    assert!(worst.load(Ordering::SeqCst) <= PLACES);
    assert_eq!(taken(&places), 0);
}

/// Tasks of one kind start in the order they asked: the pools hand them out nearest first.
#[test]
fn a_kind_keeps_the_order_of_its_tasks() {
    let places = Arc::new(Places::new(1));
    let order = Rc::new(RefCell::new(Vec::new()));
    let held = places.take();
    let mut tasks: VecDeque<Task> = (0..5)
        .map(|number| {
            let order = Rc::clone(&order);
            Task::new(places.run(Kind::Meshes, 1, async move {
                order.borrow_mut().push(number);
            }))
        })
        .collect();
    for task in &mut tasks {
        assert!(!task.poll());
    }
    drop(held);
    while let Some(next) = tasks.iter().position(|task| task.rung() > 0) {
        let mut task = tasks.remove(next).unwrap();
        assert!(task.poll());
    }
    assert_eq!(*order.borrow(), [0, 1, 2, 3, 4]);
}
