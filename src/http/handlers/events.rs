use chrono::Utc;
use laravel::http::sse::{Event, EventStream};
use laravel::prelude::*;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use crate::{models::ServerEvent, services::task_manager::TaskManager};

pub async fn index(manager: Inject<TaskManager>) -> EventStream {
    let mut receiver = manager.subscribe();
    let hello = json!({
        "time": Utc::now().to_rfc3339(),
        "version": env!("CARGO_PKG_VERSION"),
    });

    EventStream::channel(async move |sender| {
        sender.send(Event::new("hello", Json(hello))).await?;

        loop {
            match receiver.recv().await {
                Ok(ServerEvent::Task { task }) => {
                    sender.send(Event::new("task", Json(*task))).await?;
                }
                Ok(ServerEvent::TaskDeleted { task_id }) => {
                    sender.send(Event::new("deleted", task_id)).await?;
                }
                Ok(ServerEvent::Hello { time }) => {
                    sender.send(Event::new("hello", time)).await?;
                }
                Err(RecvError::Lagged(_)) => {
                    sender.send(Event::new("resync", "{}")).await?;
                }
                Err(RecvError::Closed) => break,
            }
        }

        Ok(())
    })
}
