use super::*;
use std::sync::Arc;
use tokio::sync::oneshot;

#[tokio::test]
async fn admission_can_launch_a_run_at_capacity_one() {
    let tasks = Arc::new(ChatTasks::new(1, Duration::from_secs(1)).unwrap());
    let owned = tasks.clone();
    let (done, result) = oneshot::channel();
    tasks
        .submit("admission".into(), async move {
            let launched = owned
                .spawn("run".into(), CancellationToken::default(), async {})
                .await;
            let _ = done.send(launched);
        })
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), result)
            .await
            .unwrap()
            .unwrap(),
        Ok(())
    );
    tasks.close().await;
}

#[tokio::test]
async fn shutdown_does_not_hold_the_lock_needed_by_pending_admission() {
    let tasks = Arc::new(ChatTasks::new(1, Duration::from_secs(2)).unwrap());
    let owned = tasks.clone();
    let (go, ready) = oneshot::channel();
    let (done, result) = oneshot::channel();
    tasks
        .submit("admission".into(), async move {
            let _ = ready.await;
            let rejected = owned
                .spawn("run".into(), CancellationToken::default(), async {})
                .await;
            let _ = done.send(rejected);
        })
        .await
        .unwrap();
    let closing = tasks.clone();
    let close = tokio::spawn(async move { closing.close().await });
    while tasks.is_open().await {
        tokio::task::yield_now().await;
    }
    go.send(()).unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), result)
            .await
            .unwrap()
            .unwrap(),
        Err(TaskAdmissionError::Closed)
    );
    tokio::time::timeout(Duration::from_secs(1), close)
        .await
        .unwrap()
        .unwrap();
}
