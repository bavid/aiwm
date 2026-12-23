//! Document model commands — the same functions the HTTP routes call.

use std::sync::Arc;

use aiwm_core::api::doc_models::{
    self as docs, AddDocItemsDto, DocItemDetailDto, DocItemDto, DocOverviewDto, DocValuesDto,
    DocsAddedDto, StartDocJobDto, XRechnungDto,
};
use aiwm_core::db::{DocScore, DocTemplate, Job};
use aiwm_core::docmodel::Template;
use aiwm_core::App;
use tauri::State;

use crate::to_ipc;

#[tauri::command]
pub async fn doc_overview(app: State<'_, Arc<App>>) -> Result<DocOverviewDto, String> {
    to_ipc(docs::doc_overview(&app).await)
}

#[tauri::command]
pub async fn create_doc_template(
    app: State<'_, Arc<App>>,
    body: Template,
) -> Result<DocTemplate, String> {
    to_ipc(docs::create_doc_template(&app, body).await)
}

#[tauri::command]
pub async fn update_doc_template(
    app: State<'_, Arc<App>>,
    id: String,
    body: Template,
) -> Result<Option<DocTemplate>, String> {
    to_ipc(docs::update_doc_template(&app, &id, body).await)
}

#[tauri::command]
pub async fn delete_doc_template(app: State<'_, Arc<App>>, id: String) -> Result<bool, String> {
    to_ipc(docs::delete_doc_template(&app, &id).await)
}

#[tauri::command]
pub async fn doc_items(app: State<'_, Arc<App>>, id: String) -> Result<Vec<DocItemDto>, String> {
    to_ipc(docs::doc_items(&app, &id).await)
}

#[tauri::command]
pub async fn add_doc_items(
    app: State<'_, Arc<App>>,
    id: String,
    body: AddDocItemsDto,
) -> Result<DocsAddedDto, String> {
    to_ipc(docs::add_doc_items(&app, &id, body).await)
}

#[tauri::command]
pub async fn doc_scores(app: State<'_, Arc<App>>, id: String) -> Result<Vec<DocScore>, String> {
    to_ipc(docs::doc_scores(&app, &id).await)
}

#[tauri::command]
pub async fn start_doc_job(
    app: State<'_, Arc<App>>,
    id: String,
    body: StartDocJobDto,
) -> Result<Job, String> {
    to_ipc(docs::start_doc_job(&app, &id, body).await)
}

#[tauri::command]
pub async fn doc_item(
    app: State<'_, Arc<App>>,
    id: String,
) -> Result<Option<DocItemDetailDto>, String> {
    to_ipc(docs::doc_item(&app, &id).await)
}

#[tauri::command]
pub async fn save_doc_values(
    app: State<'_, Arc<App>>,
    id: String,
    body: DocValuesDto,
) -> Result<Option<DocItemDetailDto>, String> {
    to_ipc(docs::save_doc_values(&app, &id, body).await)
}

#[tauri::command]
pub async fn delete_doc_item(app: State<'_, Arc<App>>, id: String) -> Result<bool, String> {
    to_ipc(docs::delete_doc_item(&app, &id).await)
}

#[tauri::command]
pub async fn doc_xrechnung(
    app: State<'_, Arc<App>>,
    id: String,
) -> Result<Option<XRechnungDto>, String> {
    to_ipc(docs::doc_xrechnung(&app, &id).await)
}
