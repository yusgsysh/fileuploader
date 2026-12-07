use chrono::Utc;
use laravel::http::sse::{Event, EventStream};
use laravel::prelude::*;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use crate::{models::ServerEvent, services::task_manager::TaskManager};

/// SSE event names are part of the public API. Keep them here so the docs
/// contract test can compare the emitted set with the documented set.
pub const EVENT_HELLO: &str = "hello";
pub const EVENT_TASK: &str = "task";
pub const EVENT_DELETED: &str = "deleted";
pub const EVENT_RESYNC: &str = "resync";

pub async fn index(manager: Inject<TaskManager>) -> EventStream {
    let mut receiver = manager.subscribe();
    let hello = json!({
        "time": Utc::now().to_rfc3339(),
        "version": env!("CARGO_PKG_VERSION"),
    });

    EventStream::channel(async move |sender| {
        sender.send(Event::new(EVENT_HELLO, Json(hello))).await?;

        loop {
            match receiver.recv().await {
                Ok(ServerEvent::Task { task }) => {
                    sender.send(Event::new(EVENT_TASK, Json(*task))).await?;
                }
                Ok(ServerEvent::TaskDeleted { task_id }) => {
                    sender.send(Event::new(EVENT_DELETED, task_id)).await?;
                }
                Ok(ServerEvent::Hello { time }) => {
                    sender.send(Event::new(EVENT_HELLO, time)).await?;
                }
                Err(RecvError::Lagged(_)) => {
                    sender.send(Event::new(EVENT_RESYNC, "{}")).await?;
                }
                Err(RecvError::Closed) => break,
            }
        }

        Ok(())
    })
}
