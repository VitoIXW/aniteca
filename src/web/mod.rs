use std::sync::Arc;

use axum::{Router, routing::get};

use crate::config::Config;

#[derive(Clone)]
pub struct Estado {
    pub config: Arc<Config>,
}

pub fn router(estado: Estado) -> Router {
    Router::new()
        .route("/salud", get(|| async { "ok" }))
        .with_state(estado)
}
