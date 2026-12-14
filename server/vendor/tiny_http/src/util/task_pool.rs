use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// Manages a collection of threads.
///
/// A new thread is created every time all the existing threads are full.
/// Any idle thread will automatically die after a few seconds.
pub struct TaskPool {
    sharing: Arc<Sharing>,
}

struct Todo {
    // list of the tasks to be done by worker threads
    queue: VecDeque<Box<dyn FnMut() + Send>>,
    // number of idle worker threads waiting on `condvar`
    waiting_tasks: usize,
}

struct Sharing {
    todo: Mutex<Todo>,

    // condvar that will be notified whenever a task is added to `todo.queue`
    condvar: Condvar,

    // number of total worker threads running
    active_tasks: AtomicUsize,
}

/// Minimum number of active threads.
static MIN_THREADS: usize = 4;
/// Hard ceiling on concurrent worker threads so connection floods cannot exhaust
/// OS thread limits or panic the accept thread.
static MAX_THREADS: usize = 256;
/// Maximum queued tasks waiting for a busy worker before shedding excess load.
static MAX_QUEUED_TASKS: usize = 512;

struct Registration<'a> {
    nb: &'a AtomicUsize,
}

impl<'a> Registration<'a> {
    fn new(nb: &'a AtomicUsize) -> Registration<'a> {
        nb.fetch_add(1, Ordering::Release);
        Registration { nb }
    }
}

impl<'a> Drop for Registration<'a> {
    fn drop(&mut self) {
        self.nb.fetch_sub(1, Ordering::Release);
    }
}

impl TaskPool {
    pub fn new() -> TaskPool {
        let pool = TaskPool {
            sharing: Arc::new(Sharing {
                todo: Mutex::new(Todo {
                    queue: VecDeque::new(),
                    waiting_tasks: 0,
                }),
                condvar: Condvar::new(),
                active_tasks: AtomicUsize::new(0),
            }),
        };

        for _ in 0..MIN_THREADS {
            pool.add_thread(None)
        }

        pool
    }

    /// Executes a function in a thread.
    /// If no thread is available and below `MAX_THREADS`, spawns a new one.
    pub fn spawn(&self, code: Box<dyn FnMut() + Send>) {
        let mut todo = self.sharing.todo.lock().unwrap();

        if todo.queue.len() >= todo.waiting_tasks {
            if self.sharing.active_tasks.load(Ordering::Acquire) < MAX_THREADS {
                drop(todo);
                if let Err(code) = self.try_add_thread(Some(code)) {
                    let mut todo = self.sharing.todo.lock().unwrap();
                    if todo.queue.len() < MAX_QUEUED_TASKS {
                        todo.queue.push_back(code);
                        self.sharing.condvar.notify_one();
                    }
                }
                return;
            }
            if todo.queue.len() < MAX_QUEUED_TASKS {
                todo.queue.push_back(code);
                self.sharing.condvar.notify_one();
            }
        } else {
            todo.queue.push_back(code);
            self.sharing.condvar.notify_one();
        }
    }

    fn add_thread(&self, initial_fn: Option<Box<dyn FnMut() + Send>>) {
        let _ = self.try_add_thread(initial_fn);
    }

    fn try_add_thread(
        &self,
        initial_fn: Option<Box<dyn FnMut() + Send>>,
    ) -> Result<(), Box<dyn FnMut() + Send>> {
        let sharing = self.sharing.clone();
        let initial = Arc::new(Mutex::new(initial_fn));
        let worker_initial = initial.clone();

        let res = thread::Builder::new()
            .name("tiny-http-worker".into())
            .spawn(move || {
                let sharing = sharing;
                let active_guard = Registration::new(&sharing.active_tasks);

                let first = worker_initial.lock().unwrap().take();
                if let Some(mut f) = first {
                    f();
                }

                loop {
                    let mut task: Box<dyn FnMut() + Send> = {
                        let mut todo = sharing.todo.lock().unwrap();

                        let task;
                        loop {
                            if let Some(poped_task) = todo.queue.pop_front() {
                                task = poped_task;
                                break;
                            }
                            todo.waiting_tasks += 1;

                            let received =
                                if sharing.active_tasks.load(Ordering::Acquire) <= MIN_THREADS {
                                    todo = sharing.condvar.wait(todo).unwrap();
                                    true
                                } else {
                                    let (new_lock, waitres) = sharing
                                        .condvar
                                        .wait_timeout(todo, Duration::from_millis(5000))
                                        .unwrap();
                                    todo = new_lock;
                                    !waitres.timed_out()
                                };
                            todo.waiting_tasks -= 1;

                            if !received && todo.queue.is_empty()
                                && sharing.active_tasks.load(Ordering::Acquire) > MIN_THREADS
                            {
                                // Other workers may have timed out with us. Publish
                                // this retirement before releasing the queue lock.
                                drop(active_guard);
                                return;
                            }
                        }

                        task
                    };

                    task();
                }
            });
        match res {
            Ok(_) => Ok(()),
            Err(_) => match initial.lock().unwrap().take() {
                Some(code) => Err(code),
                None => Ok(()),
            },
        }
    }
}

impl Drop for TaskPool {
    fn drop(&mut self) {
        self.sharing
            .active_tasks
            .store(999_999_999, Ordering::Release);
        self.sharing.condvar.notify_all();
    }
}
