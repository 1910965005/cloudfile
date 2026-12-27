use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_platform_admin, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
    webhook::{self, Webhook, WebhookDelivery},
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateWebhookRequest {
    pub name: String,
    pub url: String,
    pub events: Option<Vec<String>>,
    pub secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookDto {
    pub id: Uuid,
    pub name: String,
    pub url: String,
    pub events: Vec<String>,
    pub enabled: bool,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Webhook> for WebhookDto {
    fn from(webhook: Webhook) -> Self {
        Self {
            id: webhook.id,
            name: webhook.name,
            url: webhook.url,
            events: webhook.events,
            enabled: webhook.enabled,
            created_by: webhook.created_by,
            created_at: webhook.created_at,
            updated_at: webhook.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookCreatedResponse {
    pub webhook: WebhookDto,
    /// Signing secret shown once at creation.
    pub secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookDeliveryDto {
    pub id: Uuid,
    pub webhook_id: Uuid,
    pub event_id: Uuid,
    pub event_action: String,
    pub payload: serde_json::Value,
    pub status: String,
    pub attempts: i32,
    pub last_status_code: Option<i32>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub delivered_at: Option<DateTime<Utc>>,
}

impl From<WebhookDelivery> for WebhookDeliveryDto {
    fn from(delivery: WebhookDelivery) -> Self {
        Self {
            id: delivery.id,
            webhook_id: delivery.webhook_id,
            event_id: delivery.event_id,
            event_action: delivery.event_action,
            payload: delivery.payload,
            status: delivery.status,
            attempts: delivery.attempts,
            last_status_code: delivery.last_status_code,
            last_error: delivery.last_error,
            created_at: delivery.created_at,
            updated_at: delivery.updated_at,
            delivered_at: delivery.delivered_at,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryListQuery {
    pub limit: Option<i64>,
}

/// Create a tenant webhook endpoint (platform administrator only).
#[utoipa::path(
    post,
    path = "/api/v1/webhooks",
    tag = "webhooks",
    operation_id = "createWebhook",
    request_body = CreateWebhookRequest,
    responses(
        (status = 201, description = "Webhook created", body = WebhookCreatedResponse),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse)
    )
)]
pub async fn create_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateWebhookRequest>,
) -> Result<(StatusCode, Json<WebhookCreatedResponse>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let (webhook, secret) = webhook::create_webhook(
        db,
        context.user.id,
        context.user.tenant_id,
        webhook::CreateWebhookInput {
            name: request.name,
            url: request.url,
            events: request.events,
            secret: request.secret,
        },
        state.webhook_allow_private_networks(),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(WebhookCreatedResponse {
            webhook: webhook.into(),
            secret,
        }),
    ))
}

/// List tenant webhook endpoints (platform administrator only).
#[utoipa::path(
    get,
    path = "/api/v1/webhooks",
    tag = "webhooks",
    operation_id = "listWebhooks",
    responses(
        (status = 200, description = "Webhook endpoints", body = Vec<WebhookDto>),
        (status = 403, description = "Platform administrator required", body = ErrorResponse)
    )
)]
pub async fn list_webhooks(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<WebhookDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let webhooks = webhook::list_webhooks(db, context.user.tenant_id).await?;
    Ok(Json(webhooks.into_iter().map(WebhookDto::from).collect()))
}

/// Delete a webhook endpoint (platform administrator only).
#[utoipa::path(
    delete,
    path = "/api/v1/webhooks/{webhook_id}",
    tag = "webhooks",
    operation_id = "deleteWebhook",
    params(("webhook_id" = Uuid, Path, description = "Webhook ID")),
    responses(
        (status = 204, description = "Webhook deleted"),
        (status = 404, description = "Not found", body = ErrorResponse)
    )
)]
pub async fn delete_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(webhook_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    webhook::delete_webhook(db, context.user.id, context.user.tenant_id, webhook_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// List recent delivery attempts for a webhook (platform administrator only).
#[utoipa::path(
    get,
    path = "/api/v1/webhooks/{webhook_id}/deliveries",
    tag = "webhooks",
    operation_id = "listWebhookDeliveries",
    params(
        ("webhook_id" = Uuid, Path, description = "Webhook ID"),
        ("limit" = Option<i64>, Query, description = "Limit (1-500, default 100)")
    ),
    responses(
        (status = 200, description = "Recent deliveries", body = Vec<WebhookDeliveryDto>),
        (status = 404, description = "Webhook not found", body = ErrorResponse)
    )
)]
pub async fn list_webhook_deliveries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(webhook_id): Path<Uuid>,
    Query(query): Query<DeliveryListQuery>,
) -> Result<Json<Vec<WebhookDeliveryDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let deliveries = webhook::list_deliveries(
        db,
        context.user.tenant_id,
        webhook_id,
        query.limit.unwrap_or(100),
    )
    .await?;
    Ok(Json(
        deliveries
            .into_iter()
            .map(WebhookDeliveryDto::from)
            .collect(),
    ))
}
