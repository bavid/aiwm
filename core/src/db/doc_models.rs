//! Storage for document models ([`crate::docmodel`]): templates, documents and
//! scores. The rules live there; this only stores.

use serde::Serialize;
use serde_json::Value;
use sqlx::{AssertSqlSafe, SqlitePool};
use uuid::Uuid;

use super::now_rfc3339;
use crate::docmodel::Template;
use crate::{CoreError, Result};

/// One document in this many is kept for testing.
const TEST_EVERY: i64 = 5;

#[derive(Debug, Clone, Serialize)]
pub struct DocTemplate {
    pub id: String,
    pub template: Template,
    pub documents: i64,
    pub verified_for_training: i64,
    pub verified_for_testing: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocItem {
    pub id: String,
    pub template_id: String,
    pub file_name: String,
    pub text: String,
    pub values: Option<Value>,
    pub read_by: Option<String>,
    pub error: Option<String>,
    pub for_testing: bool,
    pub verified_at: Option<String>,
    pub edited_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DocScore {
    pub model_id: String,
    pub model_name: String,
    pub fields_right: i64,
    pub fields_total: i64,
    pub docs_right: i64,
    pub docs_total: i64,
    pub created_at: String,
}

#[derive(sqlx::FromRow)]
struct TemplateRow {
    id: String,
    body_json: String,
    documents: i64,
    verified_for_training: i64,
    verified_for_testing: i64,
}

impl TryFrom<TemplateRow> for DocTemplate {
    type Error = CoreError;
    fn try_from(r: TemplateRow) -> Result<Self> {
        Ok(Self {
            template: serde_json::from_str(&r.body_json)
                .map_err(|e| CoreError::Db(format!("template {}: {e}", r.id)))?,
            id: r.id,
            documents: r.documents,
            verified_for_training: r.verified_for_training,
            verified_for_testing: r.verified_for_testing,
        })
    }
}

#[derive(sqlx::FromRow)]
struct ItemRow {
    id: String,
    template_id: String,
    file_name: String,
    text: String,
    values_json: Option<String>,
    read_by: Option<String>,
    error: Option<String>,
    for_testing: bool,
    verified_at: Option<String>,
    edited_at: Option<String>,
}

impl TryFrom<ItemRow> for DocItem {
    type Error = CoreError;
    fn try_from(r: ItemRow) -> Result<Self> {
        let values = r
            .values_json
            .map(|v| serde_json::from_str(&v))
            .transpose()
            .map_err(|e| CoreError::Db(format!("document {}: {e}", r.id)))?;
        Ok(Self {
            id: r.id,
            template_id: r.template_id,
            file_name: r.file_name,
            text: r.text,
            values,
            read_by: r.read_by,
            error: r.error,
            for_testing: r.for_testing,
            verified_at: r.verified_at,
            edited_at: r.edited_at,
        })
    }
}

// Only these constants are ever put into a statement; values are bound.
const SELECT_TEMPLATE: &str = "SELECT t.id, t.body_json, COUNT(i.id) AS documents, \
     COUNT(CASE WHEN i.verified_at IS NOT NULL AND NOT i.for_testing THEN 1 END) \
         AS verified_for_training, \
     COUNT(CASE WHEN i.verified_at IS NOT NULL AND i.for_testing THEN 1 END) \
         AS verified_for_testing \
     FROM doc_templates t LEFT JOIN doc_items i ON i.template_id = t.id";
const SELECT_ITEM: &str = "SELECT id, template_id, file_name, text, values_json, read_by, error, \
     for_testing, verified_at, edited_at FROM doc_items";

fn to_json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| CoreError::Db(format!("serialize: {e}")))
}

#[derive(Debug)]
pub struct DocModelRepo<'a> {
    pool: &'a SqlitePool,
}

impl<'a> DocModelRepo<'a> {
    pub(super) fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn templates(&self) -> Result<Vec<DocTemplate>> {
        sqlx::query_as::<_, TemplateRow>(AssertSqlSafe(format!(
            "{SELECT_TEMPLATE} GROUP BY t.id ORDER BY t.created_at, t.id"
        )))
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(DocTemplate::try_from)
        .collect()
    }

    pub async fn template(&self, id: &str) -> Result<Option<DocTemplate>> {
        sqlx::query_as::<_, TemplateRow>(AssertSqlSafe(format!(
            "{SELECT_TEMPLATE} WHERE t.id = $1 GROUP BY t.id"
        )))
        .bind(id)
        .fetch_optional(self.pool)
        .await?
        .map(DocTemplate::try_from)
        .transpose()
    }

    /// Returns the new template's id.
    pub async fn create_template(&self, template: &Template) -> Result<String> {
        let id = Uuid::now_v7().to_string();
        sqlx::query(
            "INSERT INTO doc_templates (id, body_json, created_at, updated_at) \
             VALUES ($1, $2, $3, $3)",
        )
        .bind(&id)
        .bind(to_json(template)?)
        .bind(now_rfc3339())
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    /// `false`: no such template. The scores go: they were for other fields.
    /// With `is_recheck`, documents have to be confirmed again.
    pub async fn update_template(
        &self,
        id: &str,
        template: &Template,
        is_recheck: bool,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        if is_recheck {
            sqlx::query("UPDATE doc_items SET verified_at = NULL WHERE template_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let done =
            sqlx::query("UPDATE doc_templates SET body_json = $2, updated_at = $3 WHERE id = $1")
                .bind(id)
                .bind(to_json(template)?)
                .bind(now_rfc3339())
                .execute(&mut *tx)
                .await?;
        sqlx::query("DELETE FROM doc_scores WHERE template_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Takes the template's documents and scores with it.
    pub async fn delete_template(&self, id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM doc_templates WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Returns the new document's id, `None` when the template already has one
    /// with the same text.
    pub async fn add_item(
        &self,
        template_id: &str,
        file_name: &str,
        text: &str,
        text_sha256: &str,
    ) -> Result<Option<String>> {
        let id = Uuid::now_v7().to_string();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO doc_splits (template_id, text_sha256, for_testing) \
             SELECT $1, $2, (COUNT(*) + 1) % $3 = 0 FROM doc_splits WHERE template_id = $1 \
             ON CONFLICT DO NOTHING",
        )
        .bind(template_id)
        .bind(text_sha256)
        .bind(TEST_EVERY)
        .execute(&mut *tx)
        .await?;
        let done = sqlx::query(
            "INSERT INTO doc_items \
                 (id, template_id, file_name, text, text_sha256, for_testing, created_at) \
             SELECT $1, $2, $3, $4, $5, for_testing, $6 \
             FROM doc_splits WHERE template_id = $2 AND text_sha256 = $5 \
             ON CONFLICT (template_id, text_sha256) DO NOTHING",
        )
        .bind(&id)
        .bind(template_id)
        .bind(file_name)
        .bind(text)
        .bind(text_sha256)
        .bind(now_rfc3339())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((done.rows_affected() > 0).then_some(id))
    }

    pub async fn items(&self, template_id: &str) -> Result<Vec<DocItem>> {
        sqlx::query_as::<_, ItemRow>(AssertSqlSafe(format!(
            "{SELECT_ITEM} WHERE template_id = $1 ORDER BY created_at, id"
        )))
        .bind(template_id)
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(DocItem::try_from)
        .collect()
    }

    pub async fn item(&self, id: &str) -> Result<Option<DocItem>> {
        sqlx::query_as::<_, ItemRow>(AssertSqlSafe(format!("{SELECT_ITEM} WHERE id = $1")))
            .bind(id)
            .fetch_optional(self.pool)
            .await?
            .map(DocItem::try_from)
            .transpose()
    }

    /// What a model read. Leaves a document alone that the user has confirmed,
    /// or changed after `asked_at`, when they asked for the reading.
    pub async fn set_read(
        &self,
        id: &str,
        read_by: &str,
        asked_at: &str,
        outcome: std::result::Result<&Value, &str>,
    ) -> Result<()> {
        let values = outcome.ok().map(to_json).transpose()?;
        sqlx::query(
            "UPDATE doc_items SET values_json = COALESCE($2, values_json), \
                 read_by = CASE WHEN $2 IS NULL THEN read_by ELSE $3 END, \
                 edited_at = CASE WHEN $2 IS NULL THEN edited_at END, error = $4 \
             WHERE id = $1 AND verified_at IS NULL \
                 AND (edited_at IS NULL OR edited_at < $5)",
        )
        .bind(id)
        .bind(values)
        .bind(read_by)
        .bind(outcome.err())
        .bind(asked_at)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// What the user typed; `false`: no such document.
    pub async fn save_values(&self, id: &str, values: &Value, is_verified: bool) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE doc_items SET values_json = $2, verified_at = $3, edited_at = $4, \
                 error = NULL WHERE id = $1",
        )
        .bind(id)
        .bind(to_json(values)?)
        .bind(is_verified.then(now_rfc3339))
        .bind(now_rfc3339())
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn delete_item(&self, id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM doc_items WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn set_score(
        &self,
        template_id: &str,
        model_id: &str,
        fields: (u32, u32),
        docs: (u32, u32),
    ) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO doc_scores (template_id, model_id, fields_right, \
                 fields_total, docs_right, docs_total, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(template_id)
        .bind(model_id)
        .bind(fields.0)
        .bind(fields.1)
        .bind(docs.0)
        .bind(docs.1)
        .bind(now_rfc3339())
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Best first.
    pub async fn scores(&self, template_id: &str) -> Result<Vec<DocScore>> {
        Ok(sqlx::query_as::<_, DocScore>(
            "SELECT s.model_id, m.name AS model_name, s.fields_right, s.fields_total, \
                 s.docs_right, s.docs_total, s.created_at \
             FROM doc_scores s JOIN models m ON m.id = s.model_id WHERE s.template_id = $1 \
             ORDER BY CAST(s.fields_right AS REAL) / MAX(s.fields_total, 1) DESC",
        )
        .bind(template_id)
        .fetch_all(self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::db::Database;
    use crate::docmodel::template::invoice;

    #[tokio::test]
    async fn every_fifth_document_is_kept_for_testing_and_no_text_comes_twice() {
        let db = Database::connect_in_memory().await.unwrap();
        let repo = db.doc_models();
        let t = repo.create_template(&invoice()).await.unwrap();
        for i in 0..10 {
            let name = format!("{i}.pdf");
            let added = repo.add_item(&t, &name, "text", &name).await.unwrap();
            assert!(added.is_some());
        }
        assert!(repo
            .add_item(&t, "x", "text", "3.pdf")
            .await
            .unwrap()
            .is_none());
        let testing: Vec<String> = repo
            .items(&t)
            .await
            .unwrap()
            .into_iter()
            .filter(|i| i.for_testing)
            .map(|i| i.file_name)
            .collect();
        assert_eq!(testing, ["4.pdf", "9.pdf"]);

        // Removed and added again: still not one to train on.
        let all = repo.items(&t).await.unwrap();
        repo.delete_item(&all[4].id).await.unwrap();
        repo.delete_item(&all[0].id).await.unwrap();
        for name in ["0.pdf", "4.pdf"] {
            repo.add_item(&t, name, "text", name).await.unwrap();
        }
        let again = repo.items(&t).await.unwrap();
        let is_test = |name: &str| again.iter().any(|i| i.file_name == name && i.for_testing);
        assert!(is_test("4.pdf") && !is_test("0.pdf"));
    }

    #[tokio::test]
    async fn a_model_never_overwrites_what_the_user_confirmed() {
        let db = Database::connect_in_memory().await.unwrap();
        let repo = db.doc_models();
        let t = repo.create_template(&invoice()).await.unwrap();
        let id = repo.add_item(&t, "a", "text", "h").await.unwrap().unwrap();
        repo.set_read(&id, "M", "2000", Ok(&json!({ "a": 1 })))
            .await
            .unwrap();
        repo.set_read(&id, "M", "2000", Err("cut off"))
            .await
            .unwrap();
        let item = repo.item(&id).await.unwrap().unwrap();
        assert_eq!(
            item.values,
            Some(json!({ "a": 1 })),
            "a failure keeps the old values"
        );
        assert_eq!(item.error.as_deref(), Some("cut off"));

        // Changed after the reading was asked for: the user's values stay.
        let typed = json!({ "a": 7 });
        repo.save_values(&id, &typed, false).await.unwrap();
        repo.set_read(&id, "M", "2000", Ok(&json!({ "a": 8 })))
            .await
            .unwrap();
        assert_eq!(repo.item(&id).await.unwrap().unwrap().values, Some(typed));
        // Asked for afterwards: they want it read again.
        repo.set_read(&id, "M", "9999", Ok(&json!({ "a": 8 })))
            .await
            .unwrap();
        let item = repo.item(&id).await.unwrap().unwrap();
        assert_eq!(
            (item.values, item.edited_at),
            (Some(json!({ "a": 8 })), None)
        );

        assert!(repo
            .save_values(&id, &json!({ "a": 2 }), true)
            .await
            .unwrap());
        repo.set_read(&id, "M", "2000", Ok(&json!({ "a": 3 })))
            .await
            .unwrap();
        let item = repo.item(&id).await.unwrap().unwrap();
        assert_eq!(item.values, Some(json!({ "a": 2 })));
        let t = repo.template(&t).await.unwrap().unwrap();
        assert_eq!((t.documents, t.verified_for_training), (1, 1));

        assert!(repo
            .update_template(&t.id, &invoice(), false)
            .await
            .unwrap());
        assert!(repo.item(&id).await.unwrap().unwrap().verified_at.is_some());
        assert!(repo.update_template(&t.id, &invoice(), true).await.unwrap());
        let item = repo.item(&id).await.unwrap().unwrap();
        assert_eq!(
            (item.verified_at, item.values),
            (None, Some(json!({ "a": 2 })))
        );
    }
}
