use serde_json::Value;
use sqlx::PgConnection;

/// À appeler dans la transaction de l'opération : l'une n'existe pas sans l'autre.
pub async fn ecrire(
    c: &mut PgConnection,
    auteur: Option<i64>,
    action: &str,
    objet: &str,
    id: Option<i64>,
    details: Value,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO journal (auteur_id, action, objet, objet_id, details) VALUES ($1,$2,$3,$4,$5)")
        .bind(auteur)
        .bind(action)
        .bind(objet)
        .bind(id)
        .bind(details)
        .execute(c)
        .await?;
    Ok(())
}
