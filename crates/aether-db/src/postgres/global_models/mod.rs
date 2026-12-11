//! Global models (the public model catalog) and the provider models bound to them.

mod pricing;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Postgres, QueryBuilder};

pub use self::pricing::{explicit_pricing_catalog_state, ExplicitPricingCatalogState};
use self::pricing::{
    validate_embedding_global_billing, validate_processing_tier_price_multipliers,
    validate_provider_model_pricing,
};
use crate::DataLayerError;

fn require(value: &str, what: &str) -> Result<(), DataLayerError> {
    match value.trim().is_empty() {
        true => Err(DataLayerError::UnexpectedValue(format!("{what} is empty"))),
        false => Ok(()),
    }
}

fn validate_global_pricing(
    price: Option<f64>,
    tiered_pricing: Option<&Value>,
    capabilities: Option<&Value>,
    config: Option<&Value>,
) -> Result<(), DataLayerError> {
    validate_embedding_global_billing(price, tiered_pricing, capabilities, config)?;
    validate_processing_tier_price_multipliers(
        "global_models.default_tiered_pricing",
        tiered_pricing,
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoredPublicGlobalModel {
    pub id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub is_active: bool,
    pub default_price_per_request: Option<f64>,
    pub default_tiered_pricing: Option<Value>,
    pub supported_capabilities: Option<Value>,
    pub config: Option<Value>,
    #[sqlx(skip)]
    pub usage_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PublicGlobalModelQuery {
    pub offset: usize,
    pub limit: usize,
    pub is_active: Option<bool>,
    pub search: Option<String>,
}

/// A provider model as listed in the public catalog, with effective prices and capabilities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoredPublicCatalogModel {
    pub id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub provider_model_name: String,
    pub name: String,
    pub display_name: String,
    pub description: Option<String>,
    pub icon_url: Option<String>,
    pub input_price_per_1m: Option<f64>,
    pub output_price_per_1m: Option<f64>,
    pub cache_creation_price_per_1m: Option<f64>,
    pub cache_read_price_per_1m: Option<f64>,
    pub supports_vision: Option<bool>,
    pub supports_function_calling: Option<bool>,
    pub supports_streaming: Option<bool>,
    pub supports_embedding: Option<bool>,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PublicCatalogModelListQuery {
    pub provider_id: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicCatalogModelSearchQuery {
    pub search: String,
    pub provider_id: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminProviderModelListQuery {
    pub provider_id: String,
    pub is_active: Option<bool>,
    pub offset: usize,
    pub limit: usize,
}

/// A global model with its provider counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoredAdminGlobalModel {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub is_active: bool,
    pub default_price_per_request: Option<f64>,
    pub default_tiered_pricing: Option<Value>,
    pub supported_capabilities: Option<Value>,
    pub config: Option<Value>,
    pub provider_count: i64,
    pub active_provider_count: i64,
    pub usage_count: i64,
    pub created_at_unix_ms: Option<i64>,
    pub updated_at_unix_secs: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminGlobalModelListQuery {
    pub offset: usize,
    pub limit: usize,
    pub is_active: Option<bool>,
    pub search: Option<String>,
}

/// A provider model joined with the global model it serves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoredAdminProviderModel {
    pub id: String,
    pub provider_id: String,
    pub global_model_id: String,
    pub provider_model_name: String,
    pub provider_model_mappings: Option<Value>,
    pub price_per_request: Option<f64>,
    pub tiered_pricing: Option<Value>,
    pub supports_vision: Option<bool>,
    pub supports_function_calling: Option<bool>,
    pub supports_streaming: Option<bool>,
    pub supports_extended_thinking: Option<bool>,
    pub supports_image_generation: Option<bool>,
    pub is_active: bool,
    pub is_available: bool,
    pub config: Option<Value>,
    pub created_at_unix_ms: Option<i64>,
    pub updated_at_unix_secs: Option<i64>,
    pub global_model_name: Option<String>,
    pub global_model_display_name: Option<String>,
    pub global_model_default_price_per_request: Option<f64>,
    pub global_model_default_tiered_pricing: Option<Value>,
    pub global_model_supported_capabilities: Option<Value>,
    pub global_model_config: Option<Value>,
}

/// The writable fields of a provider model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertAdminProviderModelRecord {
    pub id: String,
    pub provider_id: String,
    pub global_model_id: String,
    pub provider_model_name: String,
    pub provider_model_mappings: Option<Value>,
    pub price_per_request: Option<f64>,
    pub tiered_pricing: Option<Value>,
    pub supports_vision: Option<bool>,
    pub supports_function_calling: Option<bool>,
    pub supports_streaming: Option<bool>,
    pub supports_extended_thinking: Option<bool>,
    pub supports_image_generation: Option<bool>,
    pub is_active: bool,
    pub is_available: bool,
    pub config: Option<Value>,
}

impl UpsertAdminProviderModelRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        provider_id: String,
        global_model_id: String,
        provider_model_name: String,
        provider_model_mappings: Option<Value>,
        price_per_request: Option<f64>,
        tiered_pricing: Option<Value>,
        supports_vision: Option<bool>,
        supports_function_calling: Option<bool>,
        supports_streaming: Option<bool>,
        supports_extended_thinking: Option<bool>,
        supports_image_generation: Option<bool>,
        is_active: bool,
        is_available: bool,
        config: Option<Value>,
    ) -> Result<Self, DataLayerError> {
        require(&id, "models.id")?;
        require(&provider_id, "models.provider_id")?;
        require(&global_model_id, "models.global_model_id")?;
        require(&provider_model_name, "models.provider_model_name")?;
        validate_provider_model_pricing(price_per_request)?;
        validate_processing_tier_price_multipliers(
            "models.tiered_pricing",
            tiered_pricing.as_ref(),
        )?;
        Ok(Self {
            id,
            provider_id,
            global_model_id,
            provider_model_name,
            provider_model_mappings,
            price_per_request,
            tiered_pricing,
            supports_vision,
            supports_function_calling,
            supports_streaming,
            supports_extended_thinking,
            supports_image_generation,
            is_active,
            is_available,
            config,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateAdminGlobalModelRecord {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub is_active: bool,
    pub default_price_per_request: Option<f64>,
    pub default_tiered_pricing: Option<Value>,
    pub supported_capabilities: Option<Value>,
    pub config: Option<Value>,
    #[serde(default)]
    pub usage_count: Option<u64>,
}

impl CreateAdminGlobalModelRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        name: String,
        display_name: String,
        is_active: bool,
        default_price_per_request: Option<f64>,
        default_tiered_pricing: Option<Value>,
        supported_capabilities: Option<Value>,
        config: Option<Value>,
    ) -> Result<Self, DataLayerError> {
        require(&id, "global_models.id")?;
        require(&name, "global_models.name")?;
        require(&display_name, "global_models.display_name")?;
        validate_global_pricing(
            default_price_per_request,
            default_tiered_pricing.as_ref(),
            supported_capabilities.as_ref(),
            config.as_ref(),
        )?;
        Ok(Self {
            id,
            name,
            display_name,
            is_active,
            default_price_per_request,
            default_tiered_pricing,
            supported_capabilities,
            config,
            usage_count: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateAdminGlobalModelRecord {
    pub id: String,
    pub display_name: String,
    pub is_active: bool,
    pub default_price_per_request: Option<f64>,
    pub default_tiered_pricing: Option<Value>,
    pub supported_capabilities: Option<Value>,
    pub config: Option<Value>,
    #[serde(default)]
    pub usage_count: Option<u64>,
}

impl UpdateAdminGlobalModelRecord {
    pub fn new(
        id: String,
        display_name: String,
        is_active: bool,
        default_price_per_request: Option<f64>,
        default_tiered_pricing: Option<Value>,
        supported_capabilities: Option<Value>,
        config: Option<Value>,
    ) -> Result<Self, DataLayerError> {
        require(&id, "global_models.id")?;
        require(&display_name, "global_models.display_name")?;
        validate_global_pricing(
            default_price_per_request,
            default_tiered_pricing.as_ref(),
            supported_capabilities.as_ref(),
            config.as_ref(),
        )?;
        Ok(Self {
            id,
            display_name,
            is_active,
            default_price_per_request,
            default_tiered_pricing,
            supported_capabilities,
            config,
            usage_count: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredPublicGlobalModelPage {
    pub items: Vec<StoredPublicGlobalModel>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredAdminGlobalModelPage {
    pub items: Vec<StoredAdminGlobalModel>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoredProviderModelStats {
    pub provider_id: String,
    pub total_models: i64,
    pub active_models: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoredProviderActiveGlobalModel {
    pub provider_id: String,
    pub global_model_id: String,
}

const PUBLIC_GLOBAL_MODEL: &str = "SELECT id, name, display_name, is_active, \
  CAST(default_price_per_request AS DOUBLE PRECISION) AS default_price_per_request, \
  default_tiered_pricing, supported_capabilities, config FROM global_models";

const PUBLIC_CATALOG_MODEL: &str = r#"
SELECT
  m.id, m.provider_id, p.name AS provider_name, m.provider_model_name,
  COALESCE(gm.name, m.provider_model_name) AS name,
  COALESCE(NULLIF(gm.display_name, ''), m.provider_model_name) AS display_name,
  gm.config->>'description' AS description,
  gm.config->>'icon_url' AS icon_url,
  COALESCE(CAST((COALESCE(m.tiered_pricing, gm.default_tiered_pricing)->'tiers'->0->>'input_price_per_1m') AS DOUBLE PRECISION), 0.0) AS input_price_per_1m,
  COALESCE(CAST((COALESCE(m.tiered_pricing, gm.default_tiered_pricing)->'tiers'->0->>'output_price_per_1m') AS DOUBLE PRECISION), 0.0) AS output_price_per_1m,
  CAST((COALESCE(m.tiered_pricing, gm.default_tiered_pricing)->'tiers'->0->>'cache_creation_price_per_1m') AS DOUBLE PRECISION) AS cache_creation_price_per_1m,
  CAST((COALESCE(m.tiered_pricing, gm.default_tiered_pricing)->'tiers'->0->>'cache_read_price_per_1m') AS DOUBLE PRECISION) AS cache_read_price_per_1m,
  COALESCE(m.supports_vision, CAST(gm.config->>'vision' AS BOOLEAN), FALSE) AS supports_vision,
  COALESCE(m.supports_function_calling, CAST(gm.config->>'function_calling' AS BOOLEAN), FALSE) AS supports_function_calling,
  COALESCE(m.supports_streaming, CAST(gm.config->>'streaming' AS BOOLEAN), TRUE) AS supports_streaming,
  (
    COALESCE(gm.supported_capabilities::jsonb @> '["embedding"]'::jsonb, FALSE)
    OR LOWER(COALESCE(gm.config->>'embedding', 'false')) = 'true'
    OR LOWER(COALESCE(gm.config->>'model_type', '')) = 'embedding'
    OR LOWER(COALESCE(gm.config->>'type', '')) = 'embedding'
    OR COALESCE(gm.config->'capabilities' @> '["embedding"]'::jsonb, FALSE)
    OR COALESCE(gm.config->'supported_capabilities' @> '["embedding"]'::jsonb, FALSE)
    OR COALESCE(gm.config->'api_formats' @> '["openai:embedding"]'::jsonb, FALSE)
    OR COALESCE(gm.config->'api_formats' @> '["gemini:embedding"]'::jsonb, FALSE)
    OR LOWER(COALESCE(m.config->>'embedding', 'false')) = 'true'
    OR LOWER(COALESCE(m.config->>'model_type', '')) = 'embedding'
    OR LOWER(COALESCE(m.config->>'type', '')) = 'embedding'
    OR COALESCE(m.config::jsonb->'capabilities' @> '["embedding"]'::jsonb, FALSE)
    OR COALESCE(m.config::jsonb->'supported_capabilities' @> '["embedding"]'::jsonb, FALSE)
    OR COALESCE(m.config::jsonb->'api_formats' @> '["openai:embedding"]'::jsonb, FALSE)
    OR COALESCE(m.config::jsonb->'api_formats' @> '["gemini:embedding"]'::jsonb, FALSE)
  ) AS supports_embedding,
  m.is_active
FROM models m
JOIN providers p ON p.id = m.provider_id
LEFT JOIN global_models gm ON gm.id = m.global_model_id
WHERE m.is_active = TRUE AND COALESCE(m.is_available, TRUE) = TRUE
  AND p.is_active = TRUE AND COALESCE(gm.is_active, TRUE) = TRUE"#;

const PUBLIC_CATALOG_ORDER: &str =
    " ORDER BY p.provider_priority ASC, p.name ASC, COALESCE(gm.name, m.provider_model_name) ASC, m.id ASC";

const PROVIDER_MODEL: &str = r#"
SELECT
  m.id, m.provider_id, m.global_model_id, m.provider_model_name, m.provider_model_mappings,
  CAST(m.price_per_request AS DOUBLE PRECISION) AS price_per_request,
  m.tiered_pricing, m.supports_vision, m.supports_function_calling, m.supports_streaming,
  m.supports_extended_thinking, m.supports_image_generation, m.is_active,
  COALESCE(m.is_available, TRUE) AS is_available,
  m.config,
  EXTRACT(EPOCH FROM m.created_at)::bigint AS created_at_unix_ms,
  EXTRACT(EPOCH FROM m.updated_at)::bigint AS updated_at_unix_secs,
  gm.name AS global_model_name,
  gm.display_name AS global_model_display_name,
  CAST(gm.default_price_per_request AS DOUBLE PRECISION) AS global_model_default_price_per_request,
  gm.default_tiered_pricing AS global_model_default_tiered_pricing,
  gm.supported_capabilities AS global_model_supported_capabilities,
  gm.config AS global_model_config
FROM models m
LEFT JOIN global_models gm ON gm.id = m.global_model_id"#;

const ADMIN_GLOBAL_MODEL: &str = r#"
SELECT
  gm.id, gm.name,
  COALESCE(NULLIF(gm.display_name, ''), gm.name) AS display_name,
  gm.is_active,
  CAST(gm.default_price_per_request AS DOUBLE PRECISION) AS default_price_per_request,
  gm.default_tiered_pricing, gm.supported_capabilities, gm.config,
  COALESCE(gm_stats.provider_count, 0) AS provider_count,
  COALESCE(gm_stats.active_provider_count, 0) AS active_provider_count,
  COALESCE(gm.usage_count, 0)::bigint AS usage_count,
  EXTRACT(EPOCH FROM gm.created_at)::bigint AS created_at_unix_ms,
  EXTRACT(EPOCH FROM gm.updated_at)::bigint AS updated_at_unix_secs
FROM global_models gm
LEFT JOIN (
  SELECT
    m.global_model_id,
    COUNT(DISTINCT m.provider_id)::bigint AS provider_count,
    COUNT(DISTINCT CASE
      WHEN m.is_active = TRUE AND COALESCE(m.is_available, TRUE) = TRUE AND p.is_active = TRUE
      THEN m.provider_id END)::bigint AS active_provider_count
  FROM models m
  JOIN providers p ON p.id = m.provider_id
  GROUP BY m.global_model_id
) gm_stats ON gm_stats.global_model_id = gm.id"#;

/// `ILIKE %search%` on the name columns, when a non-blank search is given.
fn push_search<'a>(
    builder: &mut QueryBuilder<'a, Postgres>,
    columns: &[&str],
    search: Option<&str>,
) {
    let Some(search) = search.map(str::trim).filter(|value| !value.is_empty()) else {
        return;
    };
    let pattern = format!("%{search}%");
    builder.push(" AND (");
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            builder.push(" OR ");
        }
        builder
            .push(*column)
            .push(" ILIKE ")
            .push_bind(pattern.clone());
    }
    builder.push(")");
}

fn push_page(builder: &mut QueryBuilder<'_, Postgres>, offset: usize, limit: usize) {
    builder
        .push(" OFFSET ")
        .push_bind(offset as i64)
        .push(" LIMIT ")
        .push_bind(limit as i64);
}

#[derive(Debug, Clone)]
pub struct SqlxGlobalModelReadRepository {
    pool: PgPool,
}

impl SqlxGlobalModelReadRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list_public_models(
        &self,
        query: &PublicGlobalModelQuery,
    ) -> Result<StoredPublicGlobalModelPage, DataLayerError> {
        let filter = |builder: &mut QueryBuilder<'_, Postgres>| {
            builder
                .push(" WHERE is_active = ")
                .push_bind(query.is_active.unwrap_or(true));
            push_search(builder, &["name", "display_name"], query.search.as_deref());
        };
        let mut count = QueryBuilder::new("SELECT COUNT(id) FROM global_models");
        filter(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;
        let mut list = QueryBuilder::new(PUBLIC_GLOBAL_MODEL);
        filter(&mut list);
        list.push(" ORDER BY name ASC");
        push_page(&mut list, query.offset, query.limit);
        let items = list.build_query_as().fetch_all(&self.pool).await?;
        Ok(StoredPublicGlobalModelPage {
            items: validated_public(items)?,
            total: total.max(0) as usize,
        })
    }

    pub async fn get_public_model_by_name(
        &self,
        model_name: &str,
    ) -> Result<Option<StoredPublicGlobalModel>, DataLayerError> {
        let sql = format!("{PUBLIC_GLOBAL_MODEL} WHERE name = $1 AND is_active = TRUE LIMIT 1");
        let model = sqlx::query_as(&sql)
            .bind(model_name)
            .fetch_optional(&self.pool)
            .await?;
        Ok(validated_public(model.into_iter().collect())?.pop())
    }

    pub async fn list_public_catalog_models(
        &self,
        query: &PublicCatalogModelListQuery,
    ) -> Result<Vec<StoredPublicCatalogModel>, DataLayerError> {
        let mut builder = public_catalog_query(query.provider_id.as_deref(), None);
        push_page(&mut builder, query.offset, query.limit);
        Ok(builder.build_query_as().fetch_all(&self.pool).await?)
    }

    pub async fn search_public_catalog_models(
        &self,
        query: &PublicCatalogModelSearchQuery,
    ) -> Result<Vec<StoredPublicCatalogModel>, DataLayerError> {
        let mut builder = public_catalog_query(query.provider_id.as_deref(), Some(&query.search));
        builder.push(" LIMIT ").push_bind(query.limit as i64);
        Ok(builder.build_query_as().fetch_all(&self.pool).await?)
    }

    pub async fn list_provider_model_stats(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderModelStats>, DataLayerError> {
        Ok(sqlx::query_as(
            "SELECT provider_id, COUNT(id) AS total_models, \
               COALESCE(SUM(CASE WHEN is_active = TRUE THEN 1 ELSE 0 END), 0)::bigint AS active_models \
             FROM models WHERE provider_id = ANY($1) GROUP BY provider_id ORDER BY provider_id ASC",
        )
        .bind(provider_ids)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn list_active_global_model_ids_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderActiveGlobalModel>, DataLayerError> {
        Ok(sqlx::query_as(
            "SELECT DISTINCT provider_id, global_model_id FROM models \
             WHERE provider_id = ANY($1) AND is_active = TRUE AND global_model_id IS NOT NULL \
             ORDER BY provider_id ASC, global_model_id ASC",
        )
        .bind(provider_ids)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn list_admin_provider_models(
        &self,
        query: &AdminProviderModelListQuery,
    ) -> Result<Vec<StoredAdminProviderModel>, DataLayerError> {
        let mut builder = QueryBuilder::new(PROVIDER_MODEL);
        builder
            .push(" WHERE m.provider_id = ")
            .push_bind(query.provider_id.trim().to_string());
        if let Some(is_active) = query.is_active {
            builder.push(" AND m.is_active = ").push_bind(is_active);
        }
        builder.push(" ORDER BY m.created_at DESC, m.id ASC");
        push_page(&mut builder, query.offset, query.limit);
        validated_provider_models(builder.build_query_as().fetch_all(&self.pool).await?)
    }

    pub async fn get_admin_provider_model(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Result<Option<StoredAdminProviderModel>, DataLayerError> {
        let sql = format!("{PROVIDER_MODEL} WHERE m.provider_id = $1 AND m.id = $2 LIMIT 1");
        let model = sqlx::query_as(&sql)
            .bind(provider_id)
            .bind(model_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(validated_provider_models(model.into_iter().collect())?.pop())
    }

    /// The provider's active models whose global model is active too.
    pub async fn list_admin_provider_available_source_models(
        &self,
        provider_id: &str,
    ) -> Result<Vec<StoredAdminProviderModel>, DataLayerError> {
        let sql = format!(
            "{PROVIDER_MODEL} WHERE m.provider_id = $1 AND m.is_active = TRUE AND gm.is_active = TRUE \
             ORDER BY gm.name ASC, m.created_at DESC, m.id ASC"
        );
        validated_provider_models(
            sqlx::query_as(&sql)
                .bind(provider_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn list_admin_provider_models_by_global_model_id(
        &self,
        global_model_id: &str,
    ) -> Result<Vec<StoredAdminProviderModel>, DataLayerError> {
        let sql = format!(
            "{PROVIDER_MODEL} WHERE m.global_model_id = $1 ORDER BY m.created_at DESC, m.id ASC"
        );
        validated_provider_models(
            sqlx::query_as(&sql)
                .bind(global_model_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn list_admin_global_models(
        &self,
        query: &AdminGlobalModelListQuery,
    ) -> Result<StoredAdminGlobalModelPage, DataLayerError> {
        let filter = |builder: &mut QueryBuilder<'_, Postgres>| {
            builder.push(" WHERE 1=1");
            if let Some(is_active) = query.is_active {
                builder.push(" AND gm.is_active = ").push_bind(is_active);
            }
            push_search(
                builder,
                &["gm.name", "gm.display_name"],
                query.search.as_deref(),
            );
        };
        let mut count = QueryBuilder::new("SELECT COUNT(id) FROM global_models gm");
        filter(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;
        let mut list = QueryBuilder::new(ADMIN_GLOBAL_MODEL);
        filter(&mut list);
        list.push(" ORDER BY name ASC");
        push_page(&mut list, query.offset, query.limit);
        Ok(StoredAdminGlobalModelPage {
            items: validated_global(list.build_query_as().fetch_all(&self.pool).await?)?,
            total: total.max(0) as usize,
        })
    }

    pub async fn get_admin_global_model_by_id(
        &self,
        global_model_id: &str,
    ) -> Result<Option<StoredAdminGlobalModel>, DataLayerError> {
        self.find_admin_global_model("gm.id", global_model_id).await
    }

    pub async fn get_admin_global_model_by_name(
        &self,
        model_name: &str,
    ) -> Result<Option<StoredAdminGlobalModel>, DataLayerError> {
        self.find_admin_global_model("gm.name", model_name).await
    }

    async fn find_admin_global_model(
        &self,
        column: &str,
        value: &str,
    ) -> Result<Option<StoredAdminGlobalModel>, DataLayerError> {
        let sql = format!("{ADMIN_GLOBAL_MODEL} WHERE {column} = $1 LIMIT 1");
        let model = sqlx::query_as(&sql)
            .bind(value)
            .fetch_optional(&self.pool)
            .await?;
        Ok(validated_global(model.into_iter().collect())?.pop())
    }

    pub async fn create_admin_provider_model(
        &self,
        record: &UpsertAdminProviderModelRecord,
    ) -> Result<Option<StoredAdminProviderModel>, DataLayerError> {
        let sql = "INSERT INTO models (id, provider_id, global_model_id, provider_model_name, \
            provider_model_mappings, price_per_request, tiered_pricing, supports_vision, \
            supports_function_calling, supports_streaming, supports_extended_thinking, \
            supports_image_generation, is_active, is_available, config, created_at, updated_at) \
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, NOW(), NOW()) \
            RETURNING id";
        self.write_provider_model(sql, record).await
    }

    pub async fn update_admin_provider_model(
        &self,
        record: &UpsertAdminProviderModelRecord,
    ) -> Result<Option<StoredAdminProviderModel>, DataLayerError> {
        let sql = "UPDATE models SET global_model_id = $3, provider_model_name = $4, \
            provider_model_mappings = $5, price_per_request = $6, tiered_pricing = $7, \
            supports_vision = $8, supports_function_calling = $9, supports_streaming = $10, \
            supports_extended_thinking = $11, supports_image_generation = $12, is_active = $13, \
            is_available = $14, config = $15, updated_at = NOW() \
            WHERE id = $1 AND provider_id = $2 RETURNING id";
        self.write_provider_model(sql, record).await
    }

    async fn write_provider_model(
        &self,
        sql: &str,
        record: &UpsertAdminProviderModelRecord,
    ) -> Result<Option<StoredAdminProviderModel>, DataLayerError> {
        let written: Option<String> = sqlx::query_scalar(sql)
            .bind(&record.id)
            .bind(&record.provider_id)
            .bind(&record.global_model_id)
            .bind(&record.provider_model_name)
            .bind(&record.provider_model_mappings)
            .bind(record.price_per_request)
            .bind(&record.tiered_pricing)
            .bind(record.supports_vision)
            .bind(record.supports_function_calling)
            .bind(record.supports_streaming)
            .bind(record.supports_extended_thinking)
            .bind(record.supports_image_generation)
            .bind(record.is_active)
            .bind(record.is_available)
            .bind(&record.config)
            .fetch_optional(&self.pool)
            .await?;
        match written {
            Some(_) => {
                self.get_admin_provider_model(&record.provider_id, &record.id)
                    .await
            }
            None => Ok(None),
        }
    }

    pub async fn delete_admin_provider_model(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Result<bool, DataLayerError> {
        let deleted = sqlx::query("DELETE FROM models WHERE provider_id = $1 AND id = $2")
            .bind(provider_id)
            .bind(model_id)
            .execute(&self.pool)
            .await?;
        Ok(deleted.rows_affected() > 0)
    }

    pub async fn create_admin_global_model(
        &self,
        record: &CreateAdminGlobalModelRecord,
    ) -> Result<Option<StoredAdminGlobalModel>, DataLayerError> {
        let inserted: Option<String> = sqlx::query_scalar(
            "INSERT INTO global_models (id, name, display_name, is_active, default_price_per_request, \
               default_tiered_pricing, supported_capabilities, usage_count, config, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NOW(), NOW()) RETURNING id",
        )
        .bind(&record.id)
        .bind(&record.name)
        .bind(&record.display_name)
        .bind(record.is_active)
        .bind(record.default_price_per_request)
        .bind(&record.default_tiered_pricing)
        .bind(&record.supported_capabilities)
        .bind(usage_count(record.usage_count)?.unwrap_or_default())
        .bind(&record.config)
        .fetch_optional(&self.pool)
        .await?;
        match inserted {
            Some(_) => self.get_admin_global_model_by_id(&record.id).await,
            None => Ok(None),
        }
    }

    pub async fn update_admin_global_model(
        &self,
        record: &UpdateAdminGlobalModelRecord,
    ) -> Result<Option<StoredAdminGlobalModel>, DataLayerError> {
        let updated: Option<String> = sqlx::query_scalar(
            "UPDATE global_models SET display_name = $2, is_active = $3, default_price_per_request = $4, \
               default_tiered_pricing = $5, supported_capabilities = $6, config = $7, \
               usage_count = COALESCE($8, usage_count), updated_at = NOW() \
             WHERE id = $1 RETURNING id",
        )
        .bind(&record.id)
        .bind(&record.display_name)
        .bind(record.is_active)
        .bind(record.default_price_per_request)
        .bind(&record.default_tiered_pricing)
        .bind(&record.supported_capabilities)
        .bind(&record.config)
        .bind(usage_count(record.usage_count)?)
        .fetch_optional(&self.pool)
        .await?;
        match updated {
            Some(_) => self.get_admin_global_model_by_id(&record.id).await,
            None => Ok(None),
        }
    }

    /// Deletes the global model together with every provider model bound to it.
    pub async fn delete_admin_global_model(
        &self,
        global_model_id: &str,
    ) -> Result<bool, DataLayerError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM models WHERE global_model_id = $1")
            .bind(global_model_id)
            .execute(&mut *tx)
            .await?;
        let deleted = sqlx::query("DELETE FROM global_models WHERE id = $1")
            .bind(global_model_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(deleted.rows_affected() > 0)
    }
}

fn public_catalog_query<'a>(
    provider_id: Option<&str>,
    search: Option<&str>,
) -> QueryBuilder<'a, Postgres> {
    let mut builder = QueryBuilder::new(PUBLIC_CATALOG_MODEL);
    if let Some(provider_id) = provider_id.map(str::trim).filter(|value| !value.is_empty()) {
        builder
            .push(" AND m.provider_id = ")
            .push_bind(provider_id.to_string());
    }
    push_search(
        &mut builder,
        &["m.provider_model_name", "gm.name", "gm.display_name"],
        search,
    );
    builder.push(PUBLIC_CATALOG_ORDER);
    builder
}

fn usage_count(value: Option<u64>) -> Result<Option<i64>, DataLayerError> {
    value
        .map(|value| {
            i64::try_from(value).map_err(|_| {
                DataLayerError::InvalidInput(
                    "global_models.usage_count exceeds i64 range".to_string(),
                )
            })
        })
        .transpose()
}

/// Rows must still satisfy the billing invariants their writes were checked against.
fn validated_public(
    models: Vec<StoredPublicGlobalModel>,
) -> Result<Vec<StoredPublicGlobalModel>, DataLayerError> {
    for model in &models {
        validate_embedding_global_billing(
            model.default_price_per_request,
            model.default_tiered_pricing.as_ref(),
            model.supported_capabilities.as_ref(),
            model.config.as_ref(),
        )?;
    }
    Ok(models)
}

fn validated_global(
    models: Vec<StoredAdminGlobalModel>,
) -> Result<Vec<StoredAdminGlobalModel>, DataLayerError> {
    for model in &models {
        validate_embedding_global_billing(
            model.default_price_per_request,
            model.default_tiered_pricing.as_ref(),
            model.supported_capabilities.as_ref(),
            model.config.as_ref(),
        )?;
    }
    Ok(models)
}

fn validated_provider_models(
    models: Vec<StoredAdminProviderModel>,
) -> Result<Vec<StoredAdminProviderModel>, DataLayerError> {
    for model in &models {
        validate_provider_model_pricing(model.price_per_request)?;
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    fn global(
        pricing: Value,
        capabilities: Option<Value>,
        config: Option<Value>,
    ) -> Result<(), String> {
        CreateAdminGlobalModelRecord::new(
            "g".into(),
            "m".into(),
            "M".into(),
            true,
            None,
            Some(pricing.clone()),
            capabilities.clone(),
            config.clone(),
        )
        .map(drop)
        .and(
            UpdateAdminGlobalModelRecord::new(
                "g".into(),
                "M".into(),
                true,
                None,
                Some(pricing),
                capabilities,
                config,
            )
            .map(drop),
        )
        .map_err(|err| err.to_string())
    }

    fn provider_model(price: Option<f64>, pricing: Option<Value>) -> Result<(), String> {
        UpsertAdminProviderModelRecord::new(
            "m".into(),
            "p".into(),
            "g".into(),
            "pm".into(),
            None,
            price,
            pricing,
            None,
            None,
            None,
            None,
            None,
            true,
            true,
            None,
        )
        .map(drop)
        .map_err(|err| err.to_string())
    }

    #[test]
    fn pricing_invariants_reject_unbillable_catalogs() {
        let standard = json!([{"input_price_per_1m": 1.0, "output_price_per_1m": 2.0}]);
        type Case<'a> = (Value, Option<Value>, Option<Value>, Option<&'a str>);
        let cases: &[Case] = &[
            (json!({"tiers": []}), Some(json!(["embedding"])), None, Some("embedding global model requires")),
            (json!({"tiers": []}), None, Some(json!({"api_formats": ["openai:embedding"]})), Some("embedding global model requires")),
            (json!({"tiers": [{"input_price_per_1m": 0.02}]}), Some(json!(["embedding"])), None, None),
            (json!({"tiers": standard, "processing_tiers": {"fast": {"price_multiplier": -1.0}}}), None, None,
                Some("global_models.default_tiered_pricing.processing_tiers.fast.price_multiplier must be a non-negative finite number")),
            (json!({"tiers": standard, "processing_tiers": {"fast": {"tiers": standard, "price_multiplier": "stale"}}}), None, None, None),
            (json!({"tiers": standard, "processing_tiers": {"flex": {"price_multiplier": 0.0}, "fast": {"price_multiplier": 2.5}}}), None, None, None),
            (json!({"tiers": [{"input_price_per_1m": 1.0}], "processing_tiers": {"priority": {"tiers": [{}], "price_multiplier": -1.0}}}), None, None,
                Some("processing_tiers.priority explicit catalog must contain valid")),
            (json!({"tiers": [{"input_price_per_1m": 1.0}], "processing_tiers": {
                "embedding": {"tiers": [{"up_to": null, "input_price_per_1m": 0.1, "output_price_per_1m": null}]},
                "image": {"image_output_price_default": 0.04}}}), None, None, None),
            (json!({"processing_tiers": {"priority": {"price_multiplier": 2.0}}}), None, None,
                Some("price_multiplier requires a valid Standard pricing catalog")),
            (json!({"tiers": [{"input_price_per_1m": 1.0}], "processing_tiers": null}), None, None, None),
            (json!({"tiers": [{"input_price_per_1m": 1.0}], "processing_tiers": {" Priority ": {"price_multiplier": 2.0}}}), None, None,
                Some("must be canonical lowercase without surrounding whitespace")),
        ];
        for (pricing, capabilities, config, error) in cases {
            let result = global(pricing.clone(), capabilities.clone(), config.clone());
            match error {
                Some(expected) => assert!(
                    result.as_ref().is_err_and(|e| e.contains(expected)),
                    "{pricing}: {result:?}"
                ),
                None => assert!(result.is_ok(), "{pricing}: {result:?}"),
            }
        }
        assert!(CreateAdminGlobalModelRecord::new(
            "g".into(),
            "m".into(),
            "M".into(),
            true,
            Some(0.0),
            None,
            Some(json!(["embedding"])),
            None
        )
        .is_ok());

        assert!(provider_model(Some(-0.01), None).is_err_and(
            |e| e.contains("models.price_per_request must be a non-negative finite number")
        ));
        assert!(provider_model(None, Some(json!({"processing_tiers": {"flex": {"price_multiplier": "0.5"}}})))
            .is_err_and(|e| e.contains("models.tiered_pricing.processing_tiers.flex.price_multiplier must be a non-negative finite number")));
        assert!(provider_model(None, Some(json!({"tiers": standard, "processing_tiers": {"fast": {"tiers": standard, "price_multiplier": "stale"}}}))).is_ok());
    }

    #[test]
    fn image_catalogs_need_a_runtime_reachable_price_key() {
        for (catalog, valid) in [
            (json!({"image_prices": {"default": 0.1}}), false),
            (json!({"image_output_prices": {"1024x1024": 0.1}}), false),
            (json!({"image_output_prices": {"default": 0.1}}), true),
            (
                json!({"image_output_prices": {"1024x1024:high": 0.1}}),
                true,
            ),
            (json!({"image_prices": {"1024x1024": {"high": 0.1}}}), true),
        ] {
            let state = explicit_pricing_catalog_state(&catalog);
            assert_eq!(
                state == ExplicitPricingCatalogState::Valid,
                valid,
                "{catalog}"
            );
        }
    }
}
