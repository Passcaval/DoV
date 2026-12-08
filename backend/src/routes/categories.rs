use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

use crate::{
    auth::AuthSession,
    error::{AppError, AppResult},
    state::AppState,
};

#[derive(Serialize, sqlx::FromRow)]
pub struct CategoryItem {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub sort_order: i32,
    pub is_builtin: bool,
    pub system_key: Option<String>,
    pub document_count: i64,
    pub created_at: DateTime<Utc>,
}

pub const BUILTIN_EXT_ROOT_KEY: &str = "builtin_ext_root";

pub fn normalize_extension_label(extension: &str) -> (String, String) {
    let trimmed = extension.trim().trim_start_matches('.').to_lowercase();
    if trimmed.is_empty() {
        return ("ext:__OTHER__".to_string(), "其他".to_string());
    }
    let canonical = match trimmed.as_str() {
        "jpeg" | "jpg" => "JPG".to_string(),
        "tif" | "tiff" => "TIFF".to_string(),
        "htm" | "html" => "HTML".to_string(),
        "yml" | "yaml" => "YAML".to_string(),
        "markdown" | "md" => "MD".to_string(),
        other => other
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '+')
            .take(24)
            .collect::<String>()
            .to_uppercase(),
    };
    if canonical.is_empty() {
        return ("ext:__OTHER__".to_string(), "其他".to_string());
    }
    (format!("ext:{canonical}"), canonical)
}

pub async fn ensure_extension_root(db: &sqlx::PgPool) -> AppResult<Uuid> {
    let root_id: Uuid = sqlx::query_scalar(
        "INSERT INTO categories (parent_id, name, icon, color, sort_order, is_builtin, system_key)
         VALUES (NULL, '按扩展名分类', 'layers', '#1B5FD9', -100, TRUE, $1)
         ON CONFLICT (system_key) DO UPDATE SET name = EXCLUDED.name
         RETURNING id",
    )
    .bind(BUILTIN_EXT_ROOT_KEY)
    .fetch_one(db)
    .await?;
    Ok(root_id)
}

pub async fn ensure_extension_category(db: &sqlx::PgPool, extension: &str) -> AppResult<Uuid> {
    let root_id = ensure_extension_root(db).await?;
    let (sys_key, label) = normalize_extension_label(extension);
    let cat_id: Uuid = sqlx::query_scalar(
        "INSERT INTO categories (parent_id, name, icon, color, sort_order, is_builtin, system_key)
         VALUES ($1, $2, 'folder', '#1B5FD9', 0, TRUE, $3)
         ON CONFLICT (system_key) DO UPDATE SET parent_id = EXCLUDED.parent_id, name = EXCLUDED.name
         RETURNING id",
    )
    .bind(root_id)
    .bind(&label)
    .bind(&sys_key)
    .fetch_one(db)
    .await?;
    Ok(cat_id)
}

/// Runs on startup to classify any uncategorized documents by extension and enqueue indexing.
pub async fn startup_auto_classify_uncategorized(state: &AppState) -> AppResult<usize> {
    let _ = ensure_extension_root(&state.db).await?;
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, extension FROM documents WHERE category_id IS NULL",
    )
    .fetch_all(&state.db)
    .await?;

    let mut classified = 0usize;
    for (doc_id, ext) in rows {
        let cat_id = ensure_extension_category(&state.db, &ext).await?;
        sqlx::query("UPDATE documents SET category_id = $2, updated_at = NOW() WHERE id = $1")
            .bind(doc_id)
            .bind(cat_id)
            .execute(&state.db)
            .await?;
        crate::routes::documents::enqueue_index_job(state, doc_id).await?;
        classified += 1;
    }

    Ok(classified)
}

/// One-click organize: aligns all uncategorized or non-extension-categorized documents
/// into their matching built-in extension category and refreshes their search index.
pub async fn auto_classify_uncategorized(
    State(state): State<AppState>,
    _auth: AuthSession,
) -> AppResult<Json<serde_json::Value>> {
    let rows: Vec<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, extension, category_id FROM documents",
    )
    .fetch_all(&state.db)
    .await?;

    let mut classified = 0usize;
    for (doc_id, ext, cur_cat) in rows {
        let target_cat = ensure_extension_category(&state.db, &ext).await?;
        if cur_cat != Some(target_cat) {
            sqlx::query("UPDATE documents SET category_id = $2, updated_at = NOW() WHERE id = $1")
                .bind(doc_id)
                .bind(target_cat)
                .execute(&state.db)
                .await?;
            crate::routes::documents::enqueue_index_job(&state, doc_id).await?;
            classified += 1;
        }
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "classified": classified
    })))
}

pub async fn list_categories(
    State(state): State<AppState>,
    _auth: AuthSession,
) -> AppResult<Json<Vec<CategoryItem>>> {
    let rows: Vec<CategoryItem> = sqlx::query_as(
        "SELECT c.id, c.parent_id, c.name, c.icon, c.color, c.sort_order,
                c.is_builtin, c.system_key, c.created_at,
                COUNT(d.id) AS document_count
         FROM categories c
         LEFT JOIN documents d ON d.category_id = c.id
         GROUP BY c.id
         ORDER BY c.is_builtin DESC, c.sort_order ASC, c.name ASC, c.created_at ASC",
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateCategoryRequest {
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub sort_order: Option<i32>,
}

pub async fn create_category(
    State(state): State<AppState>,
    _auth: AuthSession,
    Json(req): Json<CreateCategoryRequest>,
) -> AppResult<Json<CategoryItem>> {
    let name = req.name.trim();
    if name.is_empty() || name.len() > 80 {
        return Err(AppError::BadRequest("分类名称长度需在 1 到 80 字符之间".to_string()));
    }

    if let Some(pid) = req.parent_id {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM categories WHERE id = $1)")
            .bind(pid)
            .fetch_one(&state.db)
            .await?;
        if !exists {
            return Err(AppError::BadRequest("指定的父分类不存在".to_string()));
        }
    }

    let row: CategoryItem = sqlx::query_as(
        "INSERT INTO categories (parent_id, name, icon, color, sort_order)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, parent_id, name, icon, color, sort_order, is_builtin, system_key, created_at, 0::BIGINT AS document_count",
    )
    .bind(req.parent_id)
    .bind(name)
    .bind(req.icon.as_deref().unwrap_or("folder"))
    .bind(req.color.as_deref().unwrap_or("#1B5FD9"))
    .bind(req.sort_order.unwrap_or(0))
    .fetch_one(&state.db)
    .await?;

    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct UpdateCategoryRequest {
    pub name: Option<String>,
    /// Use Some(None) to move to root, Some(Some(uuid)) to move under parent, None to keep unchanged
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub parent_id: Option<Option<Uuid>>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub sort_order: Option<i32>,
}

pub async fn update_category(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateCategoryRequest>,
) -> AppResult<Json<CategoryItem>> {
    let existing: Option<(Option<Uuid>, String, String, String, i32, bool)> = sqlx::query_as(
        "SELECT parent_id, name, icon, color, sort_order, is_builtin FROM categories WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let Some((cur_parent, cur_name, cur_icon, cur_color, cur_sort, is_builtin)) = existing else {
        return Err(AppError::NotFound("分类不存在".to_string()));
    };

    if is_builtin {
        return Err(AppError::BadRequest("内置分类不可修改".to_string()));
    }

    let next_name = match req.name {
        Some(n) => {
            let t = n.trim().to_string();
            if t.is_empty() || t.len() > 80 {
                return Err(AppError::BadRequest("分类名称长度需在 1 到 80 字符之间".to_string()));
            }
            t
        }
        None => cur_name.clone(),
    };

    let next_parent = match req.parent_id {
        Some(maybe_pid) => {
            if let Some(pid) = maybe_pid {
                if pid == id {
                    return Err(AppError::BadRequest("不能将分类移动到自身下级".to_string()));
                }
                // Check cycle via recursive CTE
                let is_descendant: bool = sqlx::query_scalar(
                    "WITH RECURSIVE tree AS (
                        SELECT id FROM categories WHERE parent_id = $1
                        UNION ALL
                        SELECT c.id FROM categories c JOIN tree t ON c.parent_id = t.id
                    )
                    SELECT EXISTS(SELECT 1 FROM tree WHERE id = $2)",
                )
                .bind(id)
                .bind(pid)
                .fetch_one(&state.db)
                .await?;
                if is_descendant {
                    return Err(AppError::BadRequest("不能将分类移动到自己的子分类下".to_string()));
                }
            }
            maybe_pid
        }
        None => cur_parent,
    };

    let next_icon = req.icon.unwrap_or(cur_icon);
    let next_color = req.color.unwrap_or(cur_color);
    let next_sort = req.sort_order.unwrap_or(cur_sort);

    let name_changed = next_name != cur_name;

    let updated: CategoryItem = sqlx::query_as(
        "UPDATE categories
         SET parent_id = $2, name = $3, icon = $4, color = $5, sort_order = $6
         WHERE id = $1
         RETURNING id, parent_id, name, icon, color, sort_order, is_builtin, system_key, created_at,
                   (SELECT COUNT(*) FROM documents d WHERE d.category_id = categories.id) AS document_count",
    )
    .bind(id)
    .bind(next_parent)
    .bind(&next_name)
    .bind(&next_icon)
    .bind(&next_color)
    .bind(next_sort)
    .fetch_one(&state.db)
    .await?;

    if name_changed {
        let affected_docs: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM documents WHERE category_id = $1")
                .bind(id)
                .fetch_all(&state.db)
                .await?;
        for doc_id in affected_docs {
            crate::routes::documents::enqueue_index_job(&state, doc_id).await?;
        }
    }

    Ok(Json(updated))
}

pub async fn delete_category(
    State(state): State<AppState>,
    _auth: AuthSession,
    Path(id): Path<Uuid>,
) -> AppResult<Json<serde_json::Value>> {
    let is_builtin: Option<bool> =
        sqlx::query_scalar("SELECT is_builtin FROM categories WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;

    match is_builtin {
        None => return Err(AppError::NotFound("分类不存在".to_string())),
        Some(true) => return Err(AppError::BadRequest("内置分类不可删除".to_string())),
        Some(false) => {}
    }

    // Move documents in this category subtree to uncategorized (category_id = NULL) before deleting
    let affected_docs: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE sub AS (
            SELECT id FROM categories WHERE id = $1
            UNION ALL
            SELECT c.id FROM categories c JOIN sub s ON c.parent_id = s.id
        )
        UPDATE documents SET category_id = NULL, updated_at = NOW()
        WHERE category_id IN (SELECT id FROM sub)
        RETURNING id",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    let affected = sqlx::query("DELETE FROM categories WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?
        .rows_affected();

    if affected == 0 {
        return Err(AppError::NotFound("分类不存在".to_string()));
    }

    for doc_id in affected_docs {
        crate::routes::documents::enqueue_index_job(&state, doc_id).await?;
    }

    Ok(Json(serde_json::json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::{normalize_extension_label, UpdateCategoryRequest};
    use uuid::Uuid;

    #[test]
    fn normalizes_extension_labels_consistently() {
        assert_eq!(normalize_extension_label("pdf"), ("ext:PDF".into(), "PDF".into()));
        assert_eq!(normalize_extension_label(".jpeg"), ("ext:JPG".into(), "JPG".into()));
        assert_eq!(normalize_extension_label("JPG"), ("ext:JPG".into(), "JPG".into()));
        assert_eq!(normalize_extension_label("markdown"), ("ext:MD".into(), "MD".into()));
        assert_eq!(normalize_extension_label(""), ("ext:__OTHER__".into(), "其他".into()));
        assert_eq!(normalize_extension_label("dwg"), ("ext:DWG".into(), "DWG".into()));
    }

    #[test]
    fn update_category_distinguishes_omitted_and_explicit_null_parent() {
        let omitted: UpdateCategoryRequest = serde_json::from_str(r#"{"name":"Renamed"}"#).unwrap();
        assert_eq!(omitted.parent_id, None);

        let moved_root: UpdateCategoryRequest =
            serde_json::from_str(r#"{"parent_id":null}"#).unwrap();
        assert_eq!(moved_root.parent_id, Some(None));

        let id = Uuid::new_v4();
        let moved_parent: UpdateCategoryRequest =
            serde_json::from_str(&format!(r#"{{"parent_id":"{id}"}}"#)).unwrap();
        assert_eq!(moved_parent.parent_id, Some(Some(id)));
    }
}
