// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Own every chat worker until completion or awaited shutdown. No detached runs.
use exoharness_core::services::Service;
use exoharness_model_runtime::CancellationToken;
use std::{collections::HashMap, future::Future, sync::Arc, time::Duration};
use tokio::{sync::Mutex, task::JoinHandle};

struct Job {
    cancel: CancellationToken,
    task: Mutex<JoinHandle<()>>,
    submission: bool,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.get_mut().abort();
    }
}
#[derive(Default)]
struct State {
    closed: bool,
    jobs: HashMap<String, Arc<Job>>,
}
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum TaskAdmissionError {
    #[error("chat task service is closed")]
    Closed,
    #[error("run already has an owned worker")]
    Duplicate,
    #[error("owned chat worker capacity reached")]
    Capacity,
}
pub struct ChatTasks {
    state: Mutex<State>,
    shutdown: Mutex<()>,
    capacity: usize,
    drain_timeout: Duration,
}
impl Service for ChatTasks {
    const KEY: &'static str = "chat-tasks";
}
impl Default for ChatTasks {
    fn default() -> Self {
        // Includes queued workers as well as admitted Agent runs.
        Self::new(4096, Duration::from_secs(10)).expect("valid task policy")
    }
}
impl ChatTasks {
    pub fn new(capacity: usize, drain_timeout: Duration) -> Result<Self, &'static str> {
        if capacity == 0 || drain_timeout.is_zero() {
            return Err("task capacity and drain timeout must be positive");
        }
        Ok(Self {
            state: Mutex::new(State::default()),
            shutdown: Mutex::new(()),
            capacity,
            drain_timeout,
        })
    }
    pub async fn is_open(&self) -> bool {
        !self.state.lock().await.closed
    }
    pub async fn spawn<F>(
        &self,
        run: String,
        cancel: CancellationToken,
        worker: F,
    ) -> Result<(), TaskAdmissionError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.spawn_owned(run, cancel, worker, false).await
    }
    /// Own admission across HTTP disconnects, without consuming a Run slot.
    pub(crate) async fn submit<F>(&self, id: String, work: F) -> Result<(), TaskAdmissionError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.spawn_owned(id, CancellationToken::default(), work, true)
            .await
    }
    async fn spawn_owned<F>(
        &self,
        run: String,
        cancel: CancellationToken,
        worker: F,
        submission: bool,
    ) -> Result<(), TaskAdmissionError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut state = self.state.lock().await;
        if state.closed {
            return Err(TaskAdmissionError::Closed);
        }
        state
            .jobs
            .retain(|_, job| !job.task.try_lock().is_ok_and(|task| task.is_finished()));
        if state.jobs.contains_key(&run) {
            return Err(TaskAdmissionError::Duplicate);
        }
        if state
            .jobs
            .values()
            .filter(|job| job.submission == submission)
            .count()
            >= self.capacity
        {
            return Err(TaskAdmissionError::Capacity);
        }
        state.jobs.insert(
            run,
            Arc::new(Job {
                cancel,
                task: Mutex::new(tokio::spawn(worker)),
                submission,
            }),
        );
        Ok(())
    }
    pub async fn cancel(&self, run: &str) {
        if let Some(job) = self.state.lock().await.jobs.get(run) {
            job.cancel.cancel();
        }
    }
    /// All concurrent callers wait for the same drain. A deadline aborts and
    /// then joins unfinished tasks. An interrupted drain retains handles so
    /// the next close can await the same workers.
    pub async fn close(&self) -> Vec<String> {
        let _shutdown = self.shutdown.lock().await;
        let mut state = self.state.lock().await;
        state.closed = true;
        let jobs = state.jobs.clone();
        // Admissions may still call spawn to learn that shutdown rejected
        // their Run. Do not hold the state lock while waiting for them.
        drop(state);
        for job in jobs.values() {
            job.cancel.cancel();
        }
        let owned = jobs.keys().cloned().collect();
        let deadline = tokio::time::Instant::now() + self.drain_timeout;
        for job in jobs.values() {
            let mut task = job.task.lock().await;
            if task.is_finished() {
                continue;
            }
            if tokio::time::timeout_at(deadline, &mut *task).await.is_err() {
                task.abort();
                let _ = (&mut *task).await;
            }
        }
        self.state.lock().await.jobs.clear();
        owned
    }
}

#[cfg(test)]
#[path = "../../tests/unit/chat_submission.rs"]
mod submission_tests;
