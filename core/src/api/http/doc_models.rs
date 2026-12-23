//! Document model routes — thin wrappers over [`crate::api::doc_models`].

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Serialize;

use super::{error_response, ApiError, AppState};
use crate::api::doc_models::{
    self as docs, AddDocItemsDto, DocItemDto, DocOverviewDto, DocValuesDto, DocsAddedDto,
    StartDocJobDto,
};
use crate::db::{DocScore, DocTemplate, Job};
use crate::docmodel::Template;
use crate::App;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/doc-models", get(overview))
        .route("/doc-models/templates", post(create_template))
        .route(
            "/doc-models/templates/{id}",
            put(update_template).delete(delete_template),
        )
        .route(
            "/doc-models/templates/{id}/items",
            get(items).post(add_items),
        )
        .route("/doc-models/templates/{id}/scores", get(scores))
        .route("/doc-models/templates/{id}/jobs", post(start_job))
        .route(
            "/doc-models/items/{id}",
            get(item).put(save_values).delete(delete_item),
        )
        .route("/doc-models/items/{id}/xrechnung", get(xrechnung))
}

fn or_404<T: Serialize>(found: Option<T>) -> Response {
    match found {
        Some(value) => Json(value).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "it no longer exists"),
    }
}

async fn overview(State(app): AppState) -> Result<Json<DocOverviewDto>, ApiError> {
    Ok(Json(docs::doc_overview(&app).await?))
}

async fn create_template(
    State(app): AppState,
    Json(body): Json<Template>,
) -> Result<(StatusCode, Json<DocTemplate>), ApiError> {
    let template = docs::create_doc_template(&app, body).await?;
    Ok((StatusCode::CREATED, Json(template)))
}

async fn update_template(
    State(app): AppState,
    Path(id): Path<String>,
    Json(body): Json<Template>,
) -> Result<Response, ApiError> {
    Ok(or_404(docs::update_doc_template(&app, &id, body).await?))
}

async fn delete_template(
    State(app): AppState,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    docs::delete_doc_template(&app, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn items(
    State(app): AppState,
    Path(id): Path<String>,
) -> Result<Json<Vec<DocItemDto>>, ApiError> {
    Ok(Json(docs::doc_items(&app, &id).await?))
}

async fn add_items(
    State(app): AppState,
    Path(id): Path<String>,
    Json(body): Json<AddDocItemsDto>,
) -> Result<Json<DocsAddedDto>, ApiError> {
    Ok(Json(docs::add_doc_items(&app, &id, body).await?))
}

async fn scores(
    State(app): AppState,
    Path(id): Path<String>,
) -> Result<Json<Vec<DocScore>>, ApiError> {
    Ok(Json(docs::doc_scores(&app, &id).await?))
}

async fn start_job(
    State(app): AppState,
    Path(id): Path<String>,
    Json(body): Json<StartDocJobDto>,
) -> Result<(StatusCode, Json<Job>), ApiError> {
    let job = docs::start_doc_job(&app, &id, body).await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

async fn item(State(app): AppState, Path(id): Path<String>) -> Result<Response, ApiError> {
    Ok(or_404(docs::doc_item(&app, &id).await?))
}

async fn save_values(
    State(app): AppState,
    Path(id): Path<String>,
    Json(body): Json<DocValuesDto>,
) -> Result<Response, ApiError> {
    Ok(or_404(docs::save_doc_values(&app, &id, body).await?))
}

async fn delete_item(State(app): AppState, Path(id): Path<String>) -> Result<StatusCode, ApiError> {
    docs::delete_doc_item(&app, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn xrechnung(State(app): AppState, Path(id): Path<String>) -> Result<Response, ApiError> {
    Ok(or_404(docs::doc_xrechnung(&app, &id).await?))
}
