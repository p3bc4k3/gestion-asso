use anyhow::Context;
use gestion_asso::{Etat, configuration, courrier, application, demo, ouvrir_base, pages::{installation, utilisateurs}};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into()))
        .init();
    let url = std::env::var("DATABASE_URL").context("DATABASE_URL n'est pas définie (voir .env.example)")?;
    let db = ouvrir_base(&url).await.context("connexion à la base impossible")?;
    match std::env::args().nth(1).as_deref() {
        Some("demo") => {
            let avec = std::env::args().nth(2).as_deref() == Some("--config");
            demo::remplir_avec(&db, if avec { Some(configuration::lire(&std::io::read_to_string(std::io::stdin())?)?) } else { None }).await?;
            println!("Données fictives prêtes. Compte : {} / {}", demo::EMAIL, demo::MOT_DE_PASSE);
            return Ok(());
        }
        Some("configurer") => {
            let (c, empreinte) = configuration::lire(&std::io::read_to_string(std::io::stdin())?)?;
            let mut tx = db.begin().await?;
            let neuf = configuration::appliquer(&mut tx, &c, &empreinte).await?;
            tx.commit().await?;
            println!("{}", if neuf { "Configuration appliquée." } else { "Configuration déjà appliquée, rien à faire." });
            return Ok(());
        }
        Some("compte-bureau") => {
            anyhow::ensure!(std::env::var("ESSAI_LOCAL").as_deref() == Ok("1"), "réservé à un essai (ESSAI_LOCAL=1)");
            return demo::compte_bureau(&db).await;
        }
        Some("acces") => {
            let email = std::env::args().nth(2).context("indiquez l'adresse e-mail du compte")?;
            let jeton = utilisateurs::lien_de_secours(&db, &email).await?;
            println!("À ouvrir à la suite de l'adresse de votre site (valable 7 jours, une seule fois). La double authentification de ce compte est à refaire :\n\n  /invitation/{jeton}\n");
            return Ok(());
        }
        Some(a) => anyhow::bail!("commande inconnue : {a}"),
        None => {}
    }
    if let Some(code) = installation::preparer(&db).await? {
        println!("\n  Première installation. Code à saisir sur la page d'installation :\n\n      {code}\n");
    }
    let cookie_sur = std::env::var("ESSAI_LOCAL").as_deref() != Ok("1");
    let courrier = std::sync::Arc::new(courrier::Courrier::depuis_env(!cookie_sur)?);
    let etat = Etat { db, cookie_sur, double_auth: cookie_sur, courrier };
    courrier::reprendre(&etat).await?;
    let e = etat.clone();
    tokio::spawn(async move {
        loop {
            if let Err(x) = gestion_asso::pages::documents::purger(&e).await {
                tracing::error!("effacement des anciens certificats : {x:#}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(86400)).await;
        }
    });
    let adresse = std::env::var("ADRESSE").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let ecoute = tokio::net::TcpListener::bind(&adresse).await?;
    tracing::info!("à l'écoute sur http://{adresse}");
    axum::serve(ecoute, application(etat)).with_graceful_shutdown(arret()).await?;
    Ok(())
}

async fn arret() {
    let mut fin = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = fin.recv() => {} }
}
