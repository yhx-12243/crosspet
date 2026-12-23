use axum::{Router, routing::post};

pub fn router() -> Router {
    Router::new()
        .route("/write", post(super::write::http))
        .route("/deepseek/update", post(super::deepseek::http))
        .route("/ledger", post(super::ledger::http))
        .route("/session/update", post(super::session::update_http))
        .route("/session/drop", post(super::session::drop_http))
        .route("/model", post(super::model::http))
        .route("/turn/gate", post(super::turn::gate_http))
        .route("/turn/tools", post(super::turn::tools_http))
        .route("/prev", post(super::prev::http))
}
