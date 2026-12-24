//! Parcours complets, contre une vraie base PostgreSQL créée pour chaque test.
//! Les requêtes passent par le compte restreint, comme en production.
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use gestion_asso::courrier::{Courrier, Smtp};
use gestion_asso::droits::{Action, ROUTES, Role, Utilisateur};
use gestion_asso::{Etat, application, auth, demo, pages::{installation, utilisateurs}};
use http_body_util::BodyExt;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tower::ServiceExt;

async fn restreint(o: PgConnectOptions) -> PgPool {
    PgPoolOptions::new()
        .max_connections(6)
        .after_connect(|c, _| Box::pin(async move { sqlx::query("SET ROLE gestion_asso_app").execute(c).await.map(|_| ()) }))
        .connect_with(o)
        .await
        .unwrap()
}
struct Reponse {
    code: StatusCode,
    vers: String,
    cookie: Option<String>,
    corps: String,
}
#[derive(Clone)]
struct Nav {
    app: Router,
    db: PgPool,
    cookie: String,
}
impl Nav {
    fn new(db: &PgPool) -> Nav {
        Nav { app: application(Etat { db: db.clone(), cookie_sur: true, double_auth: false, courrier: Default::default() }), db: db.clone(), cookie: String::new() }
    }
    fn avec_courrier(&self, c: Courrier) -> Nav {
        Nav { app: application(Etat { db: self.db.clone(), cookie_sur: true, double_auth: false, courrier: std::sync::Arc::new(c) }), ..self.clone() }
    }
    async fn comme(&self, id: i64) -> Nav {
        let j = auth::ouvrir(&self.db, id).await.unwrap();
        Nav { cookie: format!("__Host-session={j}"), ..self.clone() }
    }
    async fn envoyer(&self, r: axum::http::request::Builder, corps: String) -> Reponse {
        let r = self.app.clone().oneshot(r.header("host", "club.test").header("cookie", &self.cookie).body(Body::from(corps)).unwrap()).await.unwrap();
        let t = |n: &str| r.headers().get(n).map(|v| v.to_str().unwrap().to_string());
        let vers = t("location").or(t("hx-redirect")).unwrap_or_default();
        let cookie = t("set-cookie").map(|c| c.split(';').next().unwrap().to_string());
        let code = r.status();
        let corps = String::from_utf8_lossy(&r.into_body().collect().await.unwrap().to_bytes()).into_owned();
        Reponse { code, vers, cookie, corps }
    }
    async fn get(&self, u: &str) -> Reponse {
        self.envoyer(Request::get(u), String::new()).await
    }
    async fn post(&self, u: &str, champs: &[(&str, &str)]) -> Reponse {
        let r = Request::post(u).header("origin", "https://club.test").header("content-type", "application/x-www-form-urlencoded");
        self.envoyer(r, serde_html_form::to_string(champs).unwrap()).await
    }
}
async fn compte(db: &PgPool, role: Role, sante: bool) -> i64 {
    sqlx::query_scalar("INSERT INTO utilisateur (nom, email, role, sante) VALUES ($1, $1 || '-' || gen_random_uuid() || '@x.fr', $2, $3) RETURNING id")
        .bind(role.code()).bind(role).bind(sante).fetch_one(db).await.unwrap()
}
/// Base de démonstration et navigateur connecté en administrateur.
async fn pret(o: PgConnectOptions) -> Nav {
    let db = restreint(o).await;
    demo::remplir(&db).await.unwrap();
    let id = sqlx::query_scalar("SELECT id FROM utilisateur").fetch_one(&db).await.unwrap();
    Nav::new(&db).comme(id).await
}
async fn nombre(db: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}
async fn personne(db: &PgPool, prenom: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM personne WHERE prenom = $1").bind(prenom).fetch_one(db).await.unwrap()
}
async fn du(db: &PgPool, prenom: &str) -> i64 {
    sqlx::query_scalar("SELECT sum(centimes)::bigint FROM adhesion_ligne l JOIN adhesion a ON a.id = l.adhesion_id JOIN personne p ON p.id = a.personne_id WHERE p.prenom = $1").bind(prenom).fetch_one(db).await.unwrap()
}
fn fiche<'a>(prenom: &'a str, famille: &'a str, email: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![("famille", famille), ("prenom", prenom), ("nom", "Martin"), ("naissance", "2014-05-06"), ("lieu", "1"), ("responsable", "Anne Martin"), ("tel1", "06 39 98 20 00"), ("email", email), ("reglement", "1")]
}
fn avec<'a>(v: &[(&'a str, &'a str)], k: &'a str, x: &'a str) -> Vec<(&'a str, &'a str)> {
    v.iter().copied().filter(|p| p.0 != k).chain([(k, x)]).collect()
}

#[sqlx::test]
async fn chaque_route_respecte_les_droits(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    for (methode, chemin, action) in ROUTES {
        let url = chemin.replace("{id}", "999999").replace("{genre}", "licences").replace("{jeton}", "x").replace("{fichier}", "app.css");
        let demander = async |n: Nav| if *methode == "GET" { n.get(&url).await } else { n.post(&url, &[]).await };
        let anonyme = demander(Nav { cookie: String::new(), ..n.clone() }).await;
        if *action == Action::Public {
            assert_ne!(anonyme.code, StatusCode::FORBIDDEN, "{methode} {chemin}");
            continue;
        }
        assert_eq!((anonyme.code, anonyme.vers.as_str()), (StatusCode::SEE_OTHER, "/connexion"), "{methode} {chemin}");
        for role in Role::TOUS {
            for sante in [false, true] {
                let id = compte(&n.db, role, sante).await;
                let permis = Utilisateur { id, nom: String::new(), email: String::new(), role, sante }.peut(*action);
                let r = demander(n.comme(id).await).await;
                assert_eq!(r.code != StatusCode::FORBIDDEN, permis, "{methode} {chemin} {role:?} santé={sante} : {}", r.code);
                assert_ne!(r.code, StatusCode::INTERNAL_SERVER_ERROR, "{methode} {chemin}");
            }
        }
    }
    assert_eq!(n.get("/inconnu").await.code, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn formulaire_venu_d_ailleurs_refuse(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    for (cle, v) in [("origin", "https://pirate.test"), ("origin", "null"), ("x-rien", "1"), ("sec-fetch-site", "cross-site"), ("sec-fetch-site", "same-site")] {
        let r = n.envoyer(Request::post("/reglages/lieu").header(cle, v).header("content-type", "application/x-www-form-urlencoded"), "nom=Pirate".into()).await;
        assert_eq!(r.code, StatusCode::FORBIDDEN, "{cle}={v}");
    }
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM lieu WHERE nom = 'Pirate'").await, 0);
}

#[sqlx::test]
async fn installation_une_seule_fois(_: PgPoolOptions, o: PgConnectOptions) {
    let db = restreint(o).await;
    let n = Nav::new(&db);
    assert_eq!(n.get("/").await.vers, "/installation");
    let code = installation::preparer(&db).await.unwrap().unwrap();
    let base = vec![("code", code.as_str()), ("association", "Club <b>Test</b>"), ("modele", "judo"), ("lieux", "Salle A, Salle B"), ("cotisation", "215,50"), ("nom", "Ana"), ("email", " Ana@Test.FR "), ("mdp", "un-long-mot-de-passe"), ("mdp2", "un-long-mot-de-passe")];
    for (k, v) in [("code", "faux"), ("mdp", "court"), ("mdp2", "autre-mot-de-passe"), ("email", "ana"), ("cotisation", "-3"), ("lieux", " , ")] {
        assert_eq!(n.post("/installation", &avec(&base, k, v)).await.code, StatusCode::UNPROCESSABLE_ENTITY, "{k}={v}");
    }
    assert_eq!(nombre(&db, "SELECT count(*) FROM utilisateur").await, 0);
    let r = n.post("/installation", &base).await;
    assert_eq!(r.vers, "/");
    let n2 = Nav { cookie: r.cookie.unwrap(), ..n.clone() };
    let page = n2.get("/adherents").await;
    assert!(page.corps.contains("Club &lt;b&gt;Test") && !page.corps.contains("Club <b>"));
    assert_eq!(n.post("/installation", &base).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(installation::preparer(&db).await.unwrap().is_none());
    assert_eq!(n.post("/connexion", &[("email", "ANA@test.fr"), ("mdp", "un-long-mot-de-passe")]).await.vers, "/");
}

#[sqlx::test]
async fn connexion_et_essais_limites(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let entrer = async |mdp: &str| n.post("/connexion", &[("email", demo::EMAIL), ("mdp", mdp)]).await;
    let r = entrer(demo::MOT_DE_PASSE).await;
    let moi = Nav { cookie: r.cookie.unwrap(), ..n.clone() };
    assert_eq!(moi.get("/").await.code, StatusCode::OK);
    moi.post("/deconnexion", &[]).await;
    assert_eq!(moi.get("/").await.vers, "/connexion", "une session fermée ne sert plus");
    for _ in 0..8 {
        assert!(entrer("faux").await.corps.contains("incorrect"));
    }
    assert!(entrer(demo::MOT_DE_PASSE).await.corps.contains("Trop d'essais"));
    let inconnu = n.post("/connexion", &[("email", "personne@x.fr"), ("mdp", "faux")]).await;
    assert!(inconnu.corps.contains("incorrect"), "même réponse pour un compte inconnu");
}

#[sqlx::test]
async fn invitation_puis_desactivation(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let r = n.post("/utilisateurs/nouveau", &[("nom", "Sacha"), ("email", "sacha@x.fr"), ("role", "saisie")]).await;
    let lien = r.corps.split("/invitation/").nth(1).unwrap()[..64].to_string();
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM invitation").await, 1);
    let url = format!("/invitation/{lien}");
    let anonyme = Nav { cookie: String::new(), ..n.clone() };
    assert!(anonyme.get(&url).await.corps.contains("Sacha"));
    let mdp = [("mdp", "encore-un-mot-de-passe"), ("mdp2", "encore-un-mot-de-passe")];
    let r = anonyme.post(&url, &mdp).await;
    let sacha = Nav { cookie: r.cookie.unwrap(), ..n.clone() };
    assert_eq!(sacha.get("/adherents").await.code, StatusCode::OK);
    assert_eq!(anonyme.post(&url, &mdp).await.code, StatusCode::GONE, "le lien ne sert qu'une fois");
    let id: i64 = sqlx::query_scalar("SELECT id FROM utilisateur WHERE nom = 'Sacha'").fetch_one(&n.db).await.unwrap();
    n.post(&format!("/utilisateurs/{id}"), &[("nom", "Sacha"), ("email", "sacha@x.fr"), ("role", "saisie")]).await;
    assert_eq!(sacha.get("/adherents").await.vers, "/connexion", "accès coupé tout de suite");
}

#[sqlx::test]
async fn il_reste_toujours_un_administrateur(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM utilisateur").fetch_one(&n.db).await.unwrap();
    let url = format!("/utilisateurs/{id}");
    for f in [vec![("nom", "C"), ("email", "c@x.fr"), ("role", "saisie"), ("actif", "1")], vec![("nom", "C"), ("email", "c@x.fr"), ("role", "admin")]] {
        assert!(n.post(&url, &f).await.corps.contains("dernier administrateur"));
    }
    // Deux administrateurs se retirent en même temps : un seul y parvient.
    let autre = compte(&n.db, Role::Admin, false).await;
    let (a, b) = (n.clone(), n.comme(autre).await);
    let (u1, u2) = (url.clone(), format!("/utilisateurs/{autre}"));
    let f1 = [("nom", "A"), ("email", "a@x.fr"), ("role", "lecture"), ("actif", "1")];
    let f2 = [("nom", "B"), ("email", "b@x.fr"), ("role", "lecture"), ("actif", "1")];
    tokio::join!(a.post(&u1, &f1), b.post(&u2, &f2));
    assert!(nombre(&n.db, "SELECT count(*) FROM utilisateur WHERE role = 'admin' AND actif").await >= 1);
}

#[sqlx::test]
async fn le_journal_ne_se_modifie_pas(o: PgPoolOptions, c: PgConnectOptions) {
    let n = pret(c.clone()).await;
    n.post("/reglages/lieu", &[("nom", "Annexe")]).await;
    let avant = nombre(&n.db, "SELECT count(*) FROM journal").await;
    assert!(avant > 0);
    let proprio = o.connect_with(c).await.unwrap();
    for sql in ["DELETE FROM journal", "UPDATE journal SET action = 'x'", "TRUNCATE journal"] {
        assert!(sqlx::query(sql).execute(&n.db).await.is_err(), "application : {sql}");
        assert!(sqlx::query(sql).execute(&proprio).await.is_err(), "propriétaire : {sql}");
    }
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal").await, avant);
}

#[sqlx::test]
async fn inscription_famille_et_doublons(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let f = fiche("Zoé", "", "martin@x.fr");
    let r = n.post("/adherents/nouveau", &f).await;
    assert!(r.vers.ends_with("?m=cree"), "{}", r.corps);
    assert_eq!(du(&n.db, "Zoé").await, 21500, "sans licence");
    assert!(n.post("/adherents/nouveau", &avec(&f, "prenom", "ZOE")).await.corps.contains("existe déjà"));
    assert!(n.post("/adherents/nouveau", &avec(&f, "prenom", "Max")).await.corps.contains("utilise déjà cet e-mail"));
    for (k, v) in [("naissance", "2999-01-01"), ("naissance", "31/02/2014"), ("lieu", "99"), ("email", "x"), ("tel1", ""), ("prenom", "  "), ("grade", "Rose")] {
        assert_eq!(n.post("/adherents/nouveau", &avec(&fiche("Max", "", "m@x.fr"), k, v)).await.code, StatusCode::UNPROCESSABLE_ENTITY, "{k}={v}");
    }
    // Texte hostile : enregistré tel quel, affiché sans danger, retrouvé par la recherche.
    let mut h = avec(&fiche("<script>x</script>", "", "h@x.fr"), "nom", "O'Neill\0");
    h = avec(&h, "adresse", "\" onclick=\"x");
    assert!(n.post("/adherents/nouveau", &h).await.vers.ends_with("?m=cree"));
    let page = n.get("/adherents?q=oneill%20").await.corps + &n.get("/adherents?q=o'neill").await.corps;
    assert!(page.contains("O'Neill") && !page.contains("<script>x") && !page.contains("\" onclick"));
}

#[sqlx::test]
async fn fratrie_exacte_meme_en_simultane(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    n.post("/reglages/saison", &[("annee", &(nombre(&n.db, "SELECT max(annee)::bigint FROM saison").await + 1).to_string())]).await;
    let (lina, adam) = (personne(&n.db, "Lina").await, personne(&n.db, "Adam").await);
    let envoi = async |id: i64, prenom: &str, ne: &str| {
        let f = [("version", "1"), ("prenom", prenom), ("nom", "Roux"), ("naissance", ne), ("lieu", "1"), ("responsable", "Paul Roux"), ("tel1", "06"), ("email", "roux@exemple.fr"), ("reglement", "1")];
        n.post(&format!("/adherents/{id}/reinscrire"), &f).await
    };
    let (a, b) = tokio::join!(envoi(lina, "Lina", "2016-08-19"), envoi(adam, "Adam", "2018-10-05"));
    // La seconde est refusée (fiche commune changée) ou obtient la remise : jamais deux pleins tarifs.
    let saison = nombre(&n.db, "SELECT saison_id FROM reglages").await;
    let pleins: i64 = sqlx::query_scalar("SELECT count(*) FROM adhesion WHERE saison_id = $1 AND NOT fratrie").bind(saison).fetch_one(&n.db).await.unwrap();
    assert_eq!(pleins, 1, "{:?} {:?}", a.code, b.code);
}

#[sqlx::test]
async fn modification_et_conflit(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let id = personne(&n.db, "Tom").await;
    let url = format!("/adherents/{id}/modifier");
    let f = vec![("version", "1"), ("prenom", "Tom"), ("nom", "Leroy"), ("naissance", "2010-04-18"), ("sexe", "M"), ("grade", "Bleue"), ("lieu", "2"), ("responsable", "Marc Leroy"), ("tel1", "06 39 98 10 08"), ("email", "leroy@exemple.fr"), ("adresse", "15 rue du Stade"), ("code_postal", "99200"), ("ville", "Sète"), ("reglement", "1"), ("droit_image", "1"), ("federation", "FFJDA")];
    assert!(n.get(&url).await.corps.contains("Marc Leroy"));
    // Le tarif change entre-temps : la cotisation de Tom reste figée.
    n.post("/reglages/tarifs", &[("base", "300"), ("reduit", "35"), ("fratrie", "15"), ("pass", "50"), ("plancher", "0"), ("cumul", "1"), ("reduit_grade", "Noire")]).await;
    assert!(n.post(&url, &f).await.vers.ends_with("?m=modifie"));
    assert_eq!(du(&n.db, "Tom").await, 25500);
    let d: serde_json::Value = sqlx::query_scalar("SELECT details FROM journal WHERE objet = 'personne' ORDER BY id DESC LIMIT 1").fetch_one(&n.db).await.unwrap();
    assert_eq!(d["ville"], serde_json::json!(["Bourg-Exemple", "Sète"]));
    assert!(d.get("nom").is_none(), "seuls les changements sont notés : {d}");
    assert!(n.post(&url, &avec(&f, "ville", "Agde")).await.corps.contains("modifié cette fiche entre-temps"));
    // Critère de tarif modifié : recalcul au tarif du jour.
    let f = avec(&avec(&f, "version", "2"), "grade", "Noire");
    assert!(n.post(&url, &f).await.vers.ends_with("?m=modifie"));
    assert_eq!(du(&n.db, "Tom").await, 30500);
    assert!(n.post(&url, &avec(&avec(&f, "version", "3"), "email", "roux@exemple.fr")).await.corps.contains("autre famille"));
}

#[sqlx::test]
async fn validations_en_lot(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let saison = nombre(&n.db, "SELECT saison_id FROM reglages").await;
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM adhesion WHERE saison_id = $1 AND licence IS NULL ORDER BY id").bind(saison).fetch_all(&n.db).await.unwrap();
    let deja: i64 = sqlx::query_scalar("SELECT id FROM adhesion WHERE saison_id = $1 AND licence = 'FFJDA' LIMIT 1").bind(saison).fetch_one(&n.db).await.unwrap();
    let ancienne: i64 = sqlx::query_scalar("SELECT id FROM adhesion WHERE saison_id <> $1 LIMIT 1").bind(saison).fetch_one(&n.db).await.unwrap();
    let auj = chrono::Local::now().date_naive().to_string();
    let lot = async |ids: &[i64], choix: &str, le: &str| {
        let t: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
        let mut f: Vec<(&str, &str)> = t.iter().map(|i| ("ids", i.as_str())).collect();
        f.extend([("choix", choix), ("le", le)]);
        n.post("/validations/licences", &f).await
    };
    let sans = async || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM adhesion WHERE saison_id = $1 AND licence IS NULL").bind(saison).fetch_one(&n.db).await.unwrap();
    for intrus in [999_999, ancienne] {
        let mut v = ids.clone();
        v.push(intrus);
        assert_eq!(lot(&v, "FFCO", &auj).await.code, StatusCode::NOT_FOUND);
    }
    assert_eq!(lot(&ids, "INCONNUE", &auj).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(lot(&ids, "FFCO", "2999-01-01").await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(sans().await, ids.len() as i64, "rien n'a été enregistré");
    let mut v = ids.clone();
    v.push(deja);
    assert_eq!(lot(&v, "FFCO", &auj).await.vers, "/validations/licences?m=licences");
    assert_eq!(sans().await, 0);
    let l: String = sqlx::query_scalar("SELECT licence FROM adhesion WHERE id = $1").bind(deja).fetch_one(&n.db).await.unwrap();
    assert_eq!(l, "FFJDA", "une licence déjà validée n'est pas écrasée par un lot");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'validation'").await, ids.len() as i64);
    n.post("/validations/licences/retirer", &[("ids", &deja.to_string())]).await;
    assert_eq!(sans().await, 1);
}

#[sqlx::test]
async fn nouvelle_saison_et_reinscription(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let annee = (nombre(&n.db, "SELECT max(annee)::bigint FROM saison").await + 1).to_string();
    n.post("/reglages/saison", &[("annee", &annee)]).await;
    n.post("/reglages/saison", &[("annee", &annee)]).await;
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM saison").await, 3, "double clic sans effet");
    assert!(n.get("/adherents").await.corps.contains("Aucun adhérent"));
    assert!(n.get("/reinscriptions").await.corps.contains("Jade"));
    let id = personne(&n.db, "Inès").await;
    let avant = nombre(&n.db, "SELECT count(*) FROM adhesion").await;
    let feuille = n.get(&format!("/adherents/{id}/reinscrire")).await.corps;
    assert!(feuille.contains("Julien Moreau") && feuille.contains("2013-11-20"), "informations reprises");
    let f = vec![("version", "1"), ("prenom", "Inès"), ("nom", "Moreau"), ("naissance", "2013-11-20"), ("grade", "Bleue"), ("lieu", "1"), ("responsable", "Julien Moreau"), ("tel1", "06"), ("email", "moreau@exemple.fr")];
    assert!(n.post(&format!("/adherents/{id}/reinscrire"), &f).await.corps.contains("règlement"));
    let ok = avec(&f, "reglement", "1");
    assert!(n.post(&format!("/adherents/{id}/reinscrire"), &ok).await.vers.ends_with("?m=reinscrit"));
    assert!(n.post(&format!("/adherents/{id}/reinscrire"), &avec(&ok, "version", "2")).await.corps.contains("déjà inscrite"));
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM adhesion").await, avant + 1);
    let l: Vec<Option<String>> = sqlx::query_scalar("SELECT licence FROM adhesion WHERE personne_id = $1 ORDER BY id").bind(id).fetch_all(&n.db).await.unwrap();
    assert_eq!(l, [Some("FFJDA".into()), None], "l'ancienne saison est intacte, la nouvelle repart à zéro");
}

#[sqlx::test]
async fn sante_reservee_et_tracee(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let id = personne(&n.db, "Chloé").await;
    let url = format!("/adherents/{id}/sante");
    let simple = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    assert_eq!(simple.get(&url).await.code, StatusCode::FORBIDDEN);
    for u in ["/adherents".into(), format!("/adherents/{id}?onglet=dossier"), format!("/adherents/{id}")] {
        assert!(!simple.get(&u).await.corps.contains("arachides"), "{u}");
    }
    assert!(n.get(&url).await.corps.contains("arachides"));
    n.post(&url, &[("texte", "Asthme")]).await;
    assert!(n.get(&url).await.corps.contains("Asthme"));
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'consultation'").await, 2);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE details::text ILIKE '%asthme%'").await, 0, "le contenu ne va jamais au journal");
}

#[sqlx::test]
async fn filtres_et_tris(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let ordre = async |u: &str| -> Vec<String> { n.get(u).await.corps.split("<div><strong>").skip(1).map(|x| x.split('<').next().unwrap().to_string()).collect() };
    assert_eq!(ordre("/adherents").await.len(), 12);
    assert_eq!(ordre("/adherents?q=LEA+dup").await, ["Léa Dupont"]);
    assert_eq!(ordre("/adherents?tri=age").await[0], "Hugo Dupont");
    assert_eq!(ordre("/adherents?tri=age&inverse=1").await[0], "Karim Benali");
    assert_eq!(ordre("/adherents?cours=Baby").await, ["Hugo Dupont", "Anna Faure"]);
    assert_eq!(ordre("/adherents?paiement=regle").await, ["Karim Benali", "Élodie L'Hermitte", "Tom Leroy", "Inès Moreau"]);
    assert_eq!(ordre("/adherents?lieu=Dojo+Sud&licence=oui").await, ["Milo Faure"]);
    assert_eq!(ordre("/adherents?cours=Ados+%26+Adultes&tri=nom").await.len(), 4);
    assert!(ordre("/adherents?tri=n%27importe&categorie=%00").await.is_empty());
}

#[sqlx::test]
async fn secours_du_dernier_administrateur(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    assert!(utilisateurs::lien_de_secours(&n.db, "inconnu@x.fr").await.is_err());
    let jeton = utilisateurs::lien_de_secours(&n.db, " DEMO@exemple.fr").await.unwrap();
    let mdp = [("mdp", "un-nouveau-mot-de-passe"), ("mdp2", "un-nouveau-mot-de-passe")];
    let r = Nav { cookie: String::new(), ..n.clone() }.post(&format!("/invitation/{jeton}"), &mdp).await;
    assert_eq!(r.vers, "/", "{}", r.corps);
    assert_eq!(n.get("/").await.vers, "/connexion", "les anciennes sessions sont fermées");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'invitation' AND auteur_id IS NULL").await, 1);
}

async fn adhesion(db: &PgPool, prenom: &str) -> i64 {
    sqlx::query_scalar("SELECT a.id FROM adhesion a JOIN personne p ON p.id = a.personne_id WHERE p.prenom = $1 ORDER BY a.id DESC LIMIT 1").bind(prenom).fetch_one(db).await.unwrap()
}
async fn reste(db: &PgPool, prenom: &str) -> i64 {
    let paye: i64 = sqlx::query_scalar("SELECT coalesce(sum(x.centimes), 0)::bigint FROM affectation x JOIN reglement r ON r.id = x.reglement_id WHERE x.adhesion_id = $1 AND r.etat NOT IN ('annule', 'rejete')").bind(adhesion(db, prenom).await).fetch_one(db).await.unwrap();
    du(db, prenom).await - paye
}
const ENVOI: &str = "0123456789abcdef0123456789abcdef";
fn auj() -> String {
    chrono::Local::now().date_naive().to_string()
}
fn ce_mois(plus: u32) -> String {
    use chrono::Datelike;
    (chrono::Local::now().date_naive().with_day(1).unwrap() + chrono::Months::new(plus)).to_string()
}

#[sqlx::test]
async fn cotisation_et_licence(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    assert_eq!(du(&n.db, "Inès").await, 25500);
    let avec_licence = |p: &'static str, e: &'static str| { let mut f = fiche(p, "", e); f.push(("federation", "FFCO")); f };
    n.post("/adherents/nouveau", &avec_licence("Zoé", "z@x.fr")).await;
    assert_eq!(du(&n.db, "Zoé").await, 24500);
    let mut f = avec_licence("Paul", "p@x.fr");
    f.push(("licence_offerte", "1"));
    let vu = n.post("/adherents/calcul", &f).await.corps;
    assert!(vu.contains("Licence offerte") && vu.contains("215\u{a0}€"), "{vu}");
    n.post("/adherents/nouveau", &f).await;
    assert_eq!(du(&n.db, "Paul").await, 21500);
    assert_eq!(n.post("/adherents/nouveau", &avec(&avec_licence("Max", "m@x.fr"), "federation", "FAUX")).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    // Réglages : licence offerte et tarif réduit aux Minimes, sans toucher aux inscrits, puis en les recalculant.
    let minimes: i64 = nombre(&n.db, "SELECT id FROM categorie WHERE nom = 'Minimes'").await;
    let m = minimes.to_string();
    let t = vec![("base", "200"), ("reduit", "20"), ("fratrie", "15"), ("pass", "50"), ("plancher", "0"), ("cumul", "1"), ("fed", "FFJDA"), ("prix", "41"), ("fed", "FFCO"), ("prix", "30"), ("reduit_cat", &m), ("offerte_cat", &m)];
    assert_eq!(n.post("/reglages/tarifs", &t).await.vers, "/reglages?m=tarifs");
    assert_eq!(du(&n.db, "Inès").await, 25500, "montant figé");
    let mut t2 = t.clone();
    t2.push(("appliquer", "1"));
    n.post("/reglages/tarifs", &t2).await;
    assert_eq!(du(&n.db, "Inès").await, 18000, "200 - 20, licence offerte");
    assert_eq!(du(&n.db, "Karim").await, 24100, "ceinture noire décochée, licence payante");
    assert_eq!(reste(&n.db, "Inès").await, -7500, "le paiement reçu n'a pas bougé");
    assert!(n.get(&format!("/adherents/{}?onglet=paiements", personne(&n.db, "Inès").await)).await.corps.contains("Trop-perçu"));
    // Licence validée dans une autre fédération que prévu : son prix suit.
    let tom = adhesion(&n.db, "Tom").await.to_string();
    n.post("/validations/licences", &[("ids", &tom), ("choix", "FFCO"), ("le", &auj())]).await;
    assert_eq!(du(&n.db, "Tom").await, 23000);
}

#[sqlx::test]
async fn paiement_famille_en_plusieurs_cheques(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let (lina, adam) = (adhesion(&n.db, "Lina").await, adhesion(&n.db, "Adam").await);
    let url = format!("/adherents/{}/paiement", personne(&n.db, "Lina").await);
    let feuille = n.get(&url).await.corps;
    assert!(feuille.contains("Lina") && feuille.contains("Adam") && feuille.contains("value=\"495\""), "255 + 240");
    let (l, a, j) = (lina.to_string(), adam.to_string(), auj());
    let (m0, m1, m2) = (ce_mois(0), ce_mois(1), ce_mois(2));
    let base = vec![("envoi", ENVOI), ("mode", "cheque"), ("montant", "100"), ("nb", "3"), ("le", &j), ("ids", &l), ("ids", &a), ("part", "33,34"), ("part", "33,33"), ("part", "33,33"), ("mois", &m0), ("mois", &m1), ("mois", &m2), ("numero", "1"), ("numero", "2"), ("numero", "3")];
    for (k, v) in [("montant", "101"), ("montant", "0"), ("montant", "-5"), ("montant", "9999"), ("mode", "or"), ("le", "2999-01-01"), ("envoi", "x"), ("mois", "2001-01-01"), ("part", "10")] {
        assert_eq!(n.post(&url, &avec(&base, k, v)).await.code, StatusCode::UNPROCESSABLE_ENTITY, "{k}={v}");
    }
    let avant = nombre(&n.db, "SELECT count(*) FROM reglement").await;
    // Double clic : les deux envois arrivent ensemble.
    let (r1, r2) = tokio::join!(n.post(&url, &base), n.post(&url, &base));
    assert!(r1.vers.ends_with("m=paye") && r2.vers.ends_with("m=paye"), "{}", r1.corps);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM reglement").await, avant + 3);
    assert_eq!(reste(&n.db, "Lina").await + reste(&n.db, "Adam").await, 49500 - 10000);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM reglement r WHERE centimes <> (SELECT sum(centimes) FROM affectation WHERE reglement_id = r.id)").await, 0, "chaque chèque est réparti au centime");
    // Le solde complet, puis plus rien à payer.
    let r = n.post(&url, &[("envoi", "f123456789abcdef0123456789abcdef"), ("mode", "especes"), ("montant", "395"), ("le", &j), ("ids", &l), ("ids", &a)]).await;
    assert!(r.vers.ends_with("m=paye"), "{}", r.corps);
    assert_eq!((reste(&n.db, "Lina").await, reste(&n.db, "Adam").await), (0, 0));
    assert!(n.get(&url).await.corps.contains("déjà réglé"));
}

#[sqlx::test]
async fn annulation_depot_et_rejet(o: PgPoolOptions, c: PgConnectOptions) {
    let n = pret(c.clone()).await;
    let _ = o;
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    let tresorier = n.comme(compte(&n.db, Role::Tresorier, false).await).await;
    let ids: Vec<i64> = sqlx::query_scalar("SELECT x.reglement_id FROM affectation x WHERE x.adhesion_id = $1 ORDER BY 1").bind(adhesion(&n.db, "Tom").await).fetch_all(&n.db).await.unwrap();
    assert_eq!(ids.len(), 3);
    let url = |i: usize, a: &str| format!("/paiements/{}/{a}", ids[i]);
    // Annuler : motif obligatoire, ouvert au rôle Saisie, une seule fois.
    assert_eq!(saisie.post(&url(0, "annuler"), &[("motif", "  ")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(saisie.post(&url(0, "annuler"), &[("motif", "Chèque <déchiré>")]).await.vers.ends_with("m=annule"));
    assert_eq!(reste(&n.db, "Tom").await, 8500);
    assert!(saisie.post(&url(0, "annuler"), &[("motif", "encore")]).await.corps.contains("a changé"));
    let vu = n.get(&format!("/paiements/{}", ids[0])).await.corps;
    assert!(vu.contains("Chèque &lt;déchiré&gt;") && vu.contains("Annulé par"));
    assert!(n.get("/journal").await.corps.contains("Paiement annulé"));
    // Dépôt : un chèque annulé dans le lot bloque tout.
    let s: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
    let j = auj();
    let lot = [("ids", s[0].as_str()), ("ids", &s[1]), ("le", &j)];
    assert_eq!(saisie.post("/cheques/deposer", &lot).await.code, StatusCode::FORBIDDEN);
    assert_eq!(tresorier.post("/cheques/deposer", &lot).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM remise").await, 0);
    let lot = [("ids", s[1].as_str()), ("ids", &s[2]), ("le", &j)];
    assert_eq!(tresorier.post("/cheques/deposer", &lot).await.vers, "/cheques?vue=deposes&m=depot");
    assert_eq!(tresorier.post("/cheques/deposer", &lot).await.code, StatusCode::UNPROCESSABLE_ENTITY, "pas deux fois");
    assert!(saisie.post(&url(1, "annuler"), &[("motif", "x")]).await.corps.contains("a changé"), "déposé : ne s'annule plus");
    assert_eq!(saisie.post(&url(1, "mois"), &[("mois", &ce_mois(3))]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let remise = nombre(&n.db, "SELECT max(id) FROM remise").await;
    tresorier.post(&format!("/cheques/encaisser/{remise}"), &[]).await;
    assert!(tresorier.post(&url(1, "rejeter"), &[("motif", "Sans provision")]).await.vers.ends_with("m=rejete"));
    assert_eq!(reste(&n.db, "Tom").await, 17000);
    // Le montant d'un paiement est figé jusque dans la base.
    for sql in ["UPDATE reglement SET centimes = 1", "UPDATE reglement SET mode = 'especes'", "DELETE FROM reglement", "UPDATE affectation SET centimes = 1", "DELETE FROM affectation"] {
        assert!(sqlx::query(sql).execute(&n.db).await.is_err(), "{sql}");
    }
}

#[sqlx::test]
async fn appel_des_presences(_: PgPoolOptions, o: PgConnectOptions) {
    use chrono::Datelike;
    let n = pret(o).await;
    let hier = chrono::Local::now().date_naive() - chrono::Days::new(1);
    let jour = hier.weekday().number_from_monday().to_string();
    let r = n.post("/reglages/creneau", &[("jour", &jour), ("debut", "17:30"), ("fin", "18:30"), ("cours", "Enfants"), ("lieu", "2")]).await;
    assert_eq!(r.vers, "/reglages?m=creneau");
    for (k, v) in [("fin", "17:00"), ("jour", "8"), ("lieu", "99"), ("cours", "Yoga"), ("debut", "")] {
        let f = vec![("jour", jour.as_str()), ("debut", "17:30"), ("fin", "18:30"), ("cours", "Enfants"), ("lieu", "2")];
        assert_eq!(n.post("/reglages/creneau", &avec(&f, k, v)).await.code, StatusCode::UNPROCESSABLE_ENTITY, "{k}={v}");
    }
    let k = nombre(&n.db, "SELECT max(id) FROM creneau").await.to_string();
    let le = hier.to_string();
    let prof = n.comme(compte(&n.db, Role::Professeur, false).await).await;
    let page = format!("/presences?le={le}&cours={k}");
    let vu = prof.get(&page).await.corps;
    assert!(vu.contains("Chloé") && vu.contains("Noé") && !vu.contains("Milo") && vu.contains("info santé"));
    let (chloe, milo) = (personne(&n.db, "Chloé").await.to_string(), personne(&n.db, "Milo").await.to_string());
    let pointer = async |p: &str, le: &str, present: &str| prof.post("/presences", &[("personne", p), ("cours", &k), ("le", le), ("present", present)]).await;
    pointer(&chloe, &le, "1").await;
    assert!(pointer(&chloe, &le, "1").await.corps.contains("1 présent"), "appuyer deux fois ne compte qu'une fois");
    pointer(&milo, &le, "1").await;
    let vu = prof.get(&page).await.corps;
    assert!(vu.contains("Vient de Dojo Sud") && vu.contains("2 présents"));
    assert!(pointer(&chloe, &le, "0").await.corps.contains("1 présent"));
    // Mauvais jour, futur, personne inconnue ou pas inscrite.
    let nadia = personne(&n.db, "Nadia").await.to_string();
    for (p, d) in [(&chloe, (hier - chrono::Days::new(1)).to_string()), (&chloe, (hier + chrono::Days::new(7)).to_string()), (&"999999".to_string(), le.clone()), (&nadia, le.clone())] {
        assert_eq!(pointer(p, &d, "1").await.code, StatusCode::NOT_FOUND);
    }
    prof.post("/presences/invite", &[("nom", "Léo <essai>"), ("cours", &k), ("le", &le)]).await;
    assert!(prof.get(&page).await.corps.contains("Léo &lt;essai&gt;"));
    // Le professeur voit téléphone et santé, jamais l'adresse, l'e-mail ni l'argent.
    let c = prof.get(&format!("/presences/contact/{chloe}")).await.corps;
    assert!(c.contains("arachides") && c.contains("Sophie Petit") && !c.contains("petit@") && !c.contains("Vignes") && !c.contains('€'));
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'consultation'").await, 1);
    let simple = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    assert!(!simple.get(&format!("/presences/contact/{chloe}")).await.corps.contains("arachides"));
    assert!(!simple.get(&page).await.corps.contains("info santé"));
    assert!(n.post("/reglages/creneau", &[("id", &k), ("jour", &jour), ("debut", "17:30"), ("fin", "18:30"), ("cours", "Baby"), ("lieu", "2"), ("actif", "1")]).await.corps.contains("Des présences existent"));
}

#[sqlx::test]
async fn tarifs_de_la_prochaine_saison(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let annee = nombre(&n.db, "SELECT max(annee)::bigint FROM saison").await;
    let eveil = nombre(&n.db, "SELECT id FROM categorie WHERE nom = 'Éveil'").await.to_string();
    // Cette saison : licence comprise. La prochaine : licence à part, offerte à l'Éveil.
    let t = vec![("base", "215"), ("reduit", "35"), ("fratrie", "15"), ("pass", "50"), ("plancher", "0"), ("cumul", "1"), ("fed", "FFJDA"), ("prix", "0"), ("fed", "FFCO"), ("prix", "0"), ("reduit_cat", &eveil), ("appliquer", "1")];
    n.post("/reglages/tarifs", &t).await;
    assert!(n.get("/reglages/tarifs?saison=prochaine").await.corps.contains(&format!("Tarifs {}-{}", annee + 1, annee + 2)));
    assert_eq!(nombre(&n.db, "SELECT max(annee)::bigint FROM saison").await, annee, "regarder ne crée rien");
    let p = vec![("saison", "prochaine"), ("base", "180"), ("reduit", "20"), ("fratrie", "15"), ("pass", "50"), ("plancher", "0"), ("cumul", "1"), ("fed", "FFJDA"), ("prix", "42"), ("fed", "FFCO"), ("prix", "36"), ("offerte_cat", &eveil), ("appliquer", "1")];
    assert_eq!(n.post("/reglages/tarifs", &p).await.vers, "/reglages?m=prochaine");
    assert_eq!(n.post("/reglages/tarifs", &p).await.vers, "/reglages?m=prochaine");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM saison").await, 3, "une seule saison préparée");
    assert_eq!((du(&n.db, "Inès").await, du(&n.db, "Hugo").await), (21500, 16500), "saison en cours intacte, tarif réduit compris");
    n.post("/adherents/nouveau", &{ let mut f = fiche("Zoé", "", "z@x.fr"); f.push(("federation", "FFJDA")); f }).await;
    assert_eq!(du(&n.db, "Zoé").await, 21500, "nouvelle inscription : tarif actuel");
    // Ouverture : les tarifs préparés s'appliquent.
    n.post("/reglages/saison", &[("annee", &(annee + 1).to_string())]).await;
    let id = personne(&n.db, "Inès").await;
    let f = vec![("version", "1"), ("prenom", "Inès"), ("nom", "Moreau"), ("naissance", "2013-11-20"), ("grade", "Bleue"), ("lieu", "1"), ("responsable", "Julien Moreau"), ("tel1", "06"), ("email", "moreau@exemple.fr"), ("federation", "FFJDA"), ("reglement", "1")];
    assert!(n.post(&format!("/adherents/{id}/reinscrire"), &f).await.vers.ends_with("?m=reinscrit"));
    assert_eq!(du(&n.db, "Inès").await, 21500 + 18000 + 4200, "les deux saisons");
}

#[sqlx::test]
async fn factures_et_avoirs(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let (lina, adam, tom) = (adhesion(&n.db, "Lina").await.to_string(), adhesion(&n.db, "Adam").await.to_string(), adhesion(&n.db, "Tom").await.to_string());
    let (pl, pt) = (personne(&n.db, "Lina").await.to_string(), personne(&n.db, "Tom").await.to_string());
    assert!(n.get(&format!("/factures/nouvelle?personne={pl}")).await.corps.contains("495,00\u{a0}€"));
    let vu = n.get(&format!("/factures/nouvelle?personne={pl}&choisi=1&ids={lina}")).await.corps;
    assert!(vu.contains("255,00\u{a0}€") && !vu.contains("495,00\u{a0}€"), "une seule personne cochée");
    let famille = [("personne", pl.as_str()), ("ids", &lina), ("ids", &adam)];
    let toms = [("personne", pt.as_str()), ("ids", tom.as_str())];
    // Créations simultanées : numéros qui se suivent, jamais deux fois la même personne.
    let (a, b, c) = tokio::join!(n.post("/factures", &famille), n.post("/factures", &famille), n.post("/factures", &toms));
    assert_eq!([&a, &b].iter().filter(|r| r.vers.starts_with("/factures/")).count(), 1, "{} {}", a.corps, b.corps);
    assert!(c.vers.starts_with("/factures/"));
    let rangs: Vec<i32> = sqlx::query_scalar("SELECT rang FROM facture ORDER BY rang").fetch_all(&n.db).await.unwrap();
    assert_eq!(rangs, [1, 2]);
    // Un refus ne consomme pas de numéro, et on ne facture pas la famille d'un autre.
    assert_eq!(n.post("/factures", &[("personne", &pt), ("ids", &lina)]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    // Tom a remis ses chèques : acquittée tout de suite, puis à régler si l'un est annulé.
    let ft = c.vers.split('?').next().unwrap().to_string();
    let vu = n.get(&ft).await.corps;
    assert!(vu.contains("Acquittée") && vu.contains("Chèque, reçu le") && !vu.contains("00012"), "pas de numéro de chèque");
    let cheque: i64 = sqlx::query_scalar("SELECT min(reglement_id) FROM affectation WHERE adhesion_id = $1").bind(tom.parse::<i64>().unwrap()).fetch_one(&n.db).await.unwrap();
    n.post(&format!("/paiements/{cheque}/annuler"), &[("motif", "Erreur")]).await;
    assert!(n.get(&ft).await.corps.contains("À régler"));
    assert!(n.get("/factures?etat=acquittees").await.corps.contains("Aucune facture"));
    assert!(n.get("/factures?q=ADAM").await.corps.contains("Lina Roux, Adam Roux"));
    // La facture reste telle quelle quand la fiche change.
    let t = [("base", "300"), ("reduit", "0"), ("fratrie", "0"), ("pass", "0"), ("plancher", "0"), ("appliquer", "1")];
    n.post("/reglages/tarifs", &t).await;
    let vu = n.get(&ft).await.corps;
    assert!(vu.contains("215,00\u{a0}€") && vu.contains("Le montant dû a changé"));
    // Avoir : motif obligatoire, une seule fois, puis nouvelle facture possible.
    let url = format!("{ft}/avoir");
    assert_eq!(n.post(&url, &[("motif", " ")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let (x, y) = tokio::join!(n.post(&url, &[("motif", "Tarif changé")]), n.post(&url, &[("motif", "Tarif changé")]));
    assert!(x.vers.starts_with("/factures/") && y.vers.starts_with("/factures/"));
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM facture WHERE avoir_de IS NOT NULL").await, 1);
    assert_eq!(nombre(&n.db, "SELECT sum(total)::bigint FROM facture WHERE id = 0 OR avoir_de IS NOT NULL").await, -25500);
    assert!(n.post("/factures", &toms).await.vers.starts_with("/factures/"));
    assert_eq!(nombre(&n.db, "SELECT max(rang)::bigint FROM facture").await, 4);
    let r = n.get(&format!("{ft}/pdf")).await;
    assert_eq!(r.code, StatusCode::OK);
    for sql in ["UPDATE facture SET total = 0", "DELETE FROM facture", "DELETE FROM facture_adhesion"] {
        assert!(sqlx::query(sql).execute(&n.db).await.is_err(), "{sql}");
    }
    // Sans adresse, pas de facture.
    sqlx::query("UPDATE reglages SET adresse = ''").execute(&n.db).await.unwrap();
    let (pk, k) = (personne(&n.db, "Karim").await.to_string(), adhesion(&n.db, "Karim").await.to_string());
    assert_eq!(n.post("/factures", &[("personne", &pk), ("ids", &k)]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    n.post("/reglages/association", &[("nom", "Club"), ("adresse", "2 rue <b>\r\n99100 Ville"), ("mentions", "Mention")]).await;
    let r = n.post("/factures", &[("personne", &pk), ("ids", &k)]).await;
    assert!(n.get(&r.vers).await.corps.contains("<dd>2 rue &lt;b&gt;</dd>"));
}

/// Faux serveur d'e-mails : garde les messages reçus et refuse les adresses « refuse@ ».
async fn boite() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let recus = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let r = recus.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let r = r.clone();
            tokio::spawn(async move {
                let (e, mut o) = s.into_split();
                let mut lignes = BufReader::new(e).lines();
                o.write_all(b"220 essai\r\n").await.unwrap();
                while let Ok(Some(x)) = lignes.next_line().await {
                    let rep: &[u8] = if x.starts_with("RCPT") && x.contains("refuse@") { b"550 inconnu\r\n" } else if x == "DATA" { b"354 ok\r\n" } else if x.starts_with("QUIT") { b"221 fin\r\n" } else { b"250 ok\r\n" };
                    if o.write_all(rep).await.is_err() { return }
                    if x == "DATA" {
                        let mut m = String::new();
                        while let Ok(Some(x)) = lignes.next_line().await {
                            if x == "." { break }
                            m += &(x + "\n");
                        }
                        r.lock().unwrap().push(m);
                        o.write_all(b"250 ok\r\n").await.unwrap();
                    }
                }
            });
        }
    });
    (port, recus)
}
async fn attendre(db: &PgPool) {
    for _ in 0..100 {
        if nombre(db, "SELECT count(*) FROM courriel WHERE etat IN ('a_envoyer', 'en_cours')").await == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("les e-mails ne partent pas");
}
async fn famille(db: &PgPool, prenom: &str) -> String {
    sqlx::query_scalar::<_, i64>("SELECT famille_id FROM personne WHERE prenom = $1").bind(prenom).fetch_one(db).await.unwrap().to_string()
}

#[sqlx::test]
async fn rappels_et_factures_par_courriel(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    // Hugo Dupont doit de l'argent et un certificat ; Léa Dupont, de l'argent seulement ; Roux, de l'argent.
    let (dupont, roux, karim) = (famille(&n.db, "Hugo").await, famille(&n.db, "Lina").await, famille(&n.db, "Karim").await);
    let compte = async |g: &str| n.get(&format!("/rappels?genre={g}")).await.corps.matches("name=\"ids\"").count();
    assert_eq!((compte("paiement").await, compte("certificat").await, compte("deux").await), (4, 2, 4));
    let vu = n.get(&format!("/rappels/message?genre=certificat&ids={dupont}&ids={roux}")).await.corps;
    assert!(vu.contains("Hugo : certificat") && !vu.contains("Lina") && !vu.contains("à régler\n"), "{vu}");
    let msg = |envoi: &'static str| vec![("envoi", envoi), ("genre", "deux"), ("ids", dupont.as_str()), ("ids", roux.as_str()), ("ids", karim.as_str()), ("objet", "Dossier\r\nBcc: x@x.fr"), ("corps", "Bonjour [responsable],\n[détail]\n[association] [autre]")];
    // Essai : préparé, jamais envoyé. Double clic : une seule fois. Karim ne doit rien, il ne reçoit rien.
    let m = msg(ENVOI);
    tokio::join!(n.post("/rappels", &m), n.post("/rappels", &m));
    attendre(&n.db).await;
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM courriel WHERE etat = 'essai'").await, 2);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM courriel").await, 2);
    // Sans configuration : refusé clairement.
    let absent = n.avec_courrier(Courrier::Absent);
    assert_eq!(absent.post("/rappels", &msg("a123456789abcdef0123456789abcdef")).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    // Avec un vrai serveur, et une adresse refusée.
    sqlx::query("UPDATE famille SET email = 'refuse@exemple.fr' WHERE id = $1").bind(roux.parse::<i64>().unwrap()).execute(&n.db).await.unwrap();
    let (port, recus) = boite().await;
    let transport = lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous("127.0.0.1").port(port).build();
    let vrai = n.avec_courrier(Courrier::Smtp(Smtp { transport, adresse: "club@exemple.fr".parse().unwrap() }));
    assert_eq!(vrai.post("/rappels", &msg("b123456789abcdef0123456789abcdef")).await.vers, "/courriels?m=courriels");
    attendre(&n.db).await;
    {
        let r = recus.lock().unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].contains("To: dupont@exemple.fr") && r[0].contains("Judo Club Exemple") && r[0].contains("Reply-To: contact@exemple.fr"), "{}", r[0]);
        assert!(!r[0].lines().any(|l| l.starts_with("Bcc")), "l'objet n'ajoute pas de destinataire");
    }
    let echec = nombre(&n.db, "SELECT id FROM courriel WHERE etat = 'echec'").await;
    assert!(vrai.get(&format!("/courriels/{echec}")).await.corps.contains("Renvoyer"));
    assert_eq!(vrai.post(&format!("/courriels/{echec}/renvoyer"), &[]).await.vers, "/courriels?m=courriels");
    attendre(&n.db).await;
    // Facture : PDF joint, puis sortie de la liste « non envoyées ».
    let k = adhesion(&n.db, "Karim").await.to_string();
    let f = n.post("/factures", &[("personne", &personne(&n.db, "Karim").await.to_string()), ("ids", &k)]).await.vers;
    let f = f.split('?').next().unwrap();
    assert!(n.get("/factures?etat=non-envoyees").await.corps.contains("Karim"));
    let c = [("envoi", "c123456789abcdef0123456789abcdef"), ("a", "benali@exemple.fr"), ("objet", "Votre facture"), ("corps", "Bonjour")];
    assert_eq!(vrai.post(&format!("{f}/courriel"), &c).await.vers, "/courriels?m=courriels");
    attendre(&n.db).await;
    assert!(recus.lock().unwrap().last().unwrap().contains("application/pdf"));
    assert!(!n.get("/factures?etat=non-envoyees").await.corps.contains("Karim"));
    // Arrêt en plein envoi : jamais renvoyé tout seul.
    sqlx::query("UPDATE courriel SET etat = 'en_cours'").execute(&n.db).await.unwrap();
    let avant = recus.lock().unwrap().len();
    gestion_asso::courrier::reprendre(&Etat { db: n.db.clone(), cookie_sur: true, double_auth: false, courrier: Default::default() }).await.unwrap();
    attendre(&n.db).await;
    assert_eq!(recus.lock().unwrap().len(), avant);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM courriel WHERE etat <> 'echec'").await, 0);
}

#[sqlx::test]
async fn cautions_separees(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    let (karim, du_avant) = (personne(&n.db, "Karim").await, reste(&n.db, "Karim").await);
    let url = format!("/adherents/{karim}/caution");
    let j = auj();
    let f = vec![("envoi", ENVOI), ("mode", "cheque"), ("montant", "60"), ("le", &j), ("mois", "")];
    for (k, v) in [("montant", "0"), ("mode", "or"), ("le", "2999-01-01"), ("mois", "2001-01-01")] {
        assert_eq!(saisie.post(&url, &avec(&f, k, v)).await.code, StatusCode::UNPROCESSABLE_ENTITY, "{k}={v}");
    }
    tokio::join!(saisie.post(&url, &f), saisie.post(&url, &f));
    let id = nombre(&n.db, "SELECT max(id) FROM caution").await;
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM caution").await, 3, "deux de la démonstration, une créée");
    assert_eq!(reste(&n.db, "Karim").await, du_avant, "la cotisation ne bouge pas");
    let a = |x: &str| format!("/cautions/{id}/{x}");
    assert_eq!(saisie.post(&a("encaisser"), &[]).await.code, StatusCode::FORBIDDEN);
    assert_eq!(n.post(&a("rembourser"), &[("montant", "60")]).await.code, StatusCode::UNPROCESSABLE_ENTITY, "pas encore encaissée");
    assert!(n.post(&a("encaisser"), &[]).await.vers.ends_with("m=caution"));
    assert_eq!(saisie.post(&a("rendre"), &[]).await.code, StatusCode::UNPROCESSABLE_ENTITY, "déjà encaissée");
    assert_eq!(n.post(&a("rembourser"), &[("montant", "61")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(n.post(&a("rembourser"), &[("montant", "40")]).await.code, StatusCode::UNPROCESSABLE_ENTITY, "motif demandé");
    assert!(n.post(&a("rembourser"), &[("montant", "40"), ("motif", "Kimono perdu")]).await.vers.ends_with("m=caution"));
    assert!(n.get(&format!("/cautions/{id}")).await.corps.contains("Kimono perdu"));
    assert!(sqlx::query("UPDATE caution SET centimes = 1").execute(&n.db).await.is_err());
}

#[sqlx::test]
async fn statistiques_et_exports(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    sqlx::query("UPDATE personne SET nom = '=cmd|x' WHERE prenom = 'Karim'").execute(&n.db).await.unwrap();
    let r = n.post("/exports", &[("format", "csv"), ("colonne", "nom"), ("colonne", "prenom"), ("colonne", "reste"), ("cours", "Ados & Adultes")]).await;
    let l: Vec<&str> = r.corps.trim_start_matches('\u{feff}').lines().collect();
    assert_eq!(l[0], "Nom;Prénom;Reste (€)");
    assert_eq!(l.len(), 5);
    assert!(l.contains(&"'=cmd|x;Karim;0,00") && l.contains(&"L'Hermitte;Élodie;0,00"), "{l:?}");
    assert_eq!(n.post("/exports", &[("format", "csv")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let tout = ["nom", "prenom", "naissance", "age", "sexe", "cours", "lieu", "sante"].map(|c| ("colonne", c));
    let r = n.post("/exports", &[&tout[..], &[("format", "csv")]].concat()).await;
    assert!(!r.corps.contains("arachides"));
    assert!(n.post("/exports", &[&tout[..7], &[("format", "pdf")]].concat()).await.corps.starts_with("%PDF"));
    assert_eq!(n.post("/exports", &[&tout[..7], &[("colonne", "email"), ("format", "pdf")]].concat()).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'export'").await, 3);
}

#[sqlx::test]
async fn double_authentification(_: PgPoolOptions, o: PgConnectOptions) {
    use gestion_asso::double::{code, pas_actuel};
    let n = pret(o).await;
    let app = |f: bool| application(Etat { db: n.db.clone(), cookie_sur: true, double_auth: f, courrier: Default::default() });
    let strict = Nav { app: app(true), cookie: String::new(), ..n.clone() };
    let entrer = async || { let r = strict.post("/connexion", &[("email", demo::EMAIL), ("mdp", demo::MOT_DE_PASSE)]).await; Nav { cookie: r.cookie.unwrap(), ..strict.clone() } };
    // Administrateur sans double authentification : rien d'autre n'est accessible.
    let a = entrer().await;
    for u in ["/", "/adherents", "/cheques", "/journal"] {
        assert_eq!(a.get(u).await.vers, "/securite", "{u}");
    }
    assert_eq!(a.post("/reglages/lieu", &[("nom", "Pirate")]).await.vers, "/securite");
    // Un simple compte Saisie n'y est pas obligé.
    let s = Nav { app: app(true), ..n.comme(compte(&n.db, Role::Saisie, false).await).await };
    assert_eq!(s.get("/adherents").await.code, StatusCode::OK);
    // Activation.
    let autre = entrer().await;
    let vu = a.get("/securite").await.corps;
    let cle: String = sqlx::query_scalar("SELECT totp_essai FROM utilisateur WHERE email = $1").bind(demo::EMAIL).fetch_one(&n.db).await.unwrap();
    assert!(vu.contains("<svg") && vu.contains(&cle[..4]));
    assert_eq!(a.post("/securite", &[("code", "000")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let p = pas_actuel();
    let r = a.post("/securite", &[("code", &code(&cle, p))]).await;
    let secours: Vec<String> = r.corps.split("<li>").skip(1).map(|x| x[..11].to_string()).collect();
    assert_eq!(secours.len(), 8, "{}", r.corps);
    assert_eq!(a.get("/").await.code, StatusCode::OK);
    assert_eq!(autre.get("/").await.vers, "/connexion", "l'autre session, ouverte sans code, est fermée");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE details::text ILIKE '%' || (SELECT totp FROM utilisateur WHERE totp IS NOT NULL) || '%'").await, 0);
    // Connexion suivante : le mot de passe seul n'ouvre rien.
    let b = entrer().await;
    assert_eq!(b.get("/adherents").await.vers, "/connexion/code");
    assert_eq!(b.get("/securite").await.vers, "/connexion/code");
    assert_eq!(b.post("/securite/desactiver", &[("code", "1")]).await.vers, "/connexion/code");
    assert_eq!(b.post("/connexion/code", &[("code", &code(&cle, p))]).await.code, StatusCode::UNPROCESSABLE_ENTITY, "code déjà utilisé");
    assert_eq!(b.post("/connexion/code", &[("code", &code(&cle, p + 1))]).await.vers, "/");
    assert_eq!(b.get("/adherents").await.code, StatusCode::OK);
    // Code de secours : une seule fois.
    let c = entrer().await;
    assert_eq!(c.post("/connexion/code", &[("code", &secours[0].to_uppercase())]).await.vers, "/");
    let d = entrer().await;
    assert_eq!(d.post("/connexion/code", &[("code", &secours[0])]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    for _ in 0..5 {
        d.post("/connexion/code", &[("code", "123456")]).await;
    }
    assert!(d.post("/connexion/code", &[("code", &secours[1])]).await.corps.contains("Trop d'essais"));
    assert_eq!(b.post("/securite/desactiver", &[("code", &secours[1])]).await.code, StatusCode::FORBIDDEN, "obligatoire pour ce rôle");
    // Un nouveau mot de passe ne contourne pas le code. Seul un autre administrateur réinitialise.
    let id = nombre(&n.db, "SELECT id FROM utilisateur WHERE totp IS NOT NULL").await;
    let url = format!("/utilisateurs/{id}/double");
    assert_eq!(b.post(&url, &[]).await.code, StatusCode::NOT_FOUND, "pas sur soi-même");
    let r = b.post(&format!("/utilisateurs/{id}/invitation"), &[]).await;
    let lien = r.corps.split("/invitation/").nth(1).unwrap()[..64].to_string();
    let r = strict.post(&format!("/invitation/{lien}"), &[("mdp", "un-nouveau-mot-de-passe"), ("mdp2", "un-nouveau-mot-de-passe")]).await;
    let e = Nav { cookie: r.cookie.unwrap(), ..strict.clone() };
    assert_eq!(e.get("/").await.vers, "/connexion/code");
    let collegue = n.comme(compte(&n.db, Role::Admin, false).await).await;
    assert_eq!(collegue.post(&url, &[]).await.vers, "/utilisateurs?m=double");
    assert_eq!(e.get("/").await.vers, "/connexion");
}

#[sqlx::test]
async fn sauvegarde_en_panne_signalee(o: PgPoolOptions, c: PgConnectOptions) {
    let n = pret(c.clone()).await;
    let proprio = o.connect_with(c).await.unwrap();
    assert!(!n.get("/").await.corps.contains("Sauvegarde à vérifier"), "installation du jour");
    sqlx::query("UPDATE utilisateur SET cree_le = now() - interval '3 days'").execute(&proprio).await.unwrap();
    assert!(n.get("/").await.corps.contains("Sauvegarde à vérifier"));
    sqlx::query("INSERT INTO sauvegarde (locale, distante) VALUES (true, true)").execute(&proprio).await.unwrap();
    assert!(!n.get("/").await.corps.contains("Sauvegarde à vérifier"));
    sqlx::query("UPDATE sauvegarde SET le = now() - interval '2 days'").execute(&proprio).await.unwrap();
    sqlx::query("INSERT INTO sauvegarde (locale, distante, message) VALUES (true, false, 'NAS éteint')").execute(&proprio).await.unwrap();
    assert!(n.get("/").await.corps.contains("Copie sur le NAS"));
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    assert!(!saisie.get("/").await.corps.contains("Sauvegarde à vérifier"));
}

#[sqlx::test]
async fn statistiques_a_composer(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let blocs = async |u: &str| n.get(u).await.corps.matches("section class=\"graphe\"").count();
    assert_eq!(blocs("/statistiques").await, 8);
    let vu = n.get("/statistiques").await.corps;
    assert!(vu.contains("<b>12</b>") && vu.contains("Adhérents par cours, détail par sexe") && vu.contains("Milo Faure"), "Milo ne vient plus");
    // Les filtres portent sur tout : nombres, graphiques et liste.
    let vu = n.get("/statistiques?lieu=Dojo+Nord&cours=Enfants").await.corps;
    assert!(vu.contains("<b>2</b>") && !vu.contains("Milo Faure"));
    let vide = n.get("/statistiques?lieu=Ailleurs").await;
    assert!(vide.code == StatusCode::OK && vide.corps.contains("Rien à montrer"));
    // Somme des mois = montant reçu ; somme des modes aussi.
    let recu: i64 = nombre(&n.db, "SELECT sum(x.centimes)::bigint FROM affectation x JOIN reglement r ON r.id = x.reglement_id WHERE r.etat NOT IN ('annule', 'rejete')").await;
    let total = |c: &str| -> i64 { c.split("<tbody>").nth(1).unwrap().split("</tbody>").next().unwrap().split("<tr>").skip(1).map(|l| l.rsplit("<td>").next().unwrap().chars().filter(|x| x.is_ascii_digit()).collect::<String>().parse::<i64>().unwrap() * 100).sum() };
    for gr in ["mois", "mode", "cours", "lieu"] {
        let c = n.get(&format!("/statistiques/graphique?mesure=paye&groupe={gr}&forme=colonnes")).await.corps;
        assert_eq!(total(&c), recu, "{gr}");
    }
    // Ajouter, déplacer, modifier, retirer, revenir au départ.
    let r = n.post("/statistiques/graphique", &[("mesure", "du"), ("groupe", "lieu"), ("detail", "cours"), ("forme", "colonnes"), ("lieu", "Dojo Nord")]).await;
    assert_eq!(r.vers, "/statistiques?lieu=Dojo+Nord");
    let titres = async || -> Vec<String> { n.get("/statistiques").await.corps.split("<header><h2>").skip(1).map(|x| x.split('<').next().unwrap().to_string()).collect() };
    assert_eq!(titres().await[8], "Montant dû par lieu, détail par cours");
    n.post("/statistiques/ordre", &[("i", "8"), ("action", "monter")]).await;
    assert_eq!(titres().await[7], "Montant dû par lieu, détail par cours");
    n.post("/statistiques/graphique", &[("i", "7"), ("mesure", "presences"), ("groupe", "mode"), ("forme", "parts")]).await;
    assert_eq!(titres().await[7], "Moyenne de présents par créneau");
    n.post("/statistiques/ordre", &[("i", "7"), ("action", "retirer")]).await;
    n.post("/statistiques/ordre", &[("i", "99"), ("action", "retirer")]).await;
    assert_eq!(titres().await.len(), 8);
    // Chacun ses graphiques, même en lecture seule. Un professeur n'y a pas accès.
    let lecture = n.comme(compte(&n.db, Role::Lecture, false).await).await;
    lecture.post("/statistiques/ordre", &[("i", "0"), ("action", "retirer")]).await;
    assert_eq!((lecture.get("/statistiques").await.corps.matches("section class=\"graphe\"").count(), titres().await.len()), (7, 8));
    assert_eq!(lecture.post("/statistiques/ordre", &[("action", "depart")]).await.vers, "/statistiques");
    for _ in 0..15 {
        lecture.post("/statistiques/graphique", &[("mesure", "adherents")]).await;
    }
    assert_eq!(lecture.get("/statistiques").await.corps.matches("section class=\"graphe\"").count(), 20);
    // PDF : une page au moins, avec les filtres, et noté au journal.
    for u in ["/statistiques/pdf", "/statistiques/pdf?lieu=Ailleurs", "/statistiques/pdf?cours=Enfants&saison=1"] {
        assert!(n.get(u).await.corps.starts_with("%PDF"), "{u}");
    }
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE objet = 'statistiques'").await, 3);
}

#[sqlx::test]
async fn modele_de_facture(_: PgPoolOptions, o: PgConnectOptions) {
    use base64::Engine;
    let n = pret(o).await;
    let image = |c: [u8; 3]| {
        let mut o = vec![];
        let mut e = png::Encoder::new(&mut o, 4, 2);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&c.repeat(8)).unwrap();
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(o))
    };
    let bleu = image([0, 0, 200]);
    let modele = |logo: &'static str| [("nom", "#6d64e8"), ("titre", "#283592"), ("accent", "#e01b84"), ("cotisation", "Cotisation Judo"), ("dernier", "14"), ("tampon", ""), ("logo", logo)];
    // Réservé à l'administrateur ; image, couleur et numéro vérifiés.
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    assert_eq!(saisie.post("/reglages/facture", &modele("")).await.code, StatusCode::FORBIDDEN);
    assert_eq!(n.post("/reglages/facture", &modele("data:image/png;base64,AAAA")).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let mut faux = modele("");
    faux[0].1 = "red;}";
    assert_eq!(n.post("/reglages/facture", &faux).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let bon: Vec<(&str, &str)> = modele("").into_iter().filter(|x| x.0 != "logo").chain([("logo", bleu.as_str())]).collect();
    assert_eq!(n.post("/reglages/facture", &bon).await.vers, "/reglages?m=association");
    // La suite de l'ancien outil continue, sans trou.
    let facture = async |p: &str| {
        let r = n.post("/factures", &[("personne", personne(&n.db, p).await.to_string().as_str()), ("ids", adhesion(&n.db, p).await.to_string().as_str())]).await.vers;
        r.split('?').next().unwrap().to_string()
    };
    let an = auj()[..4].to_string();
    let pl = personne(&n.db, "Lina").await;
    assert!(n.get(&format!("/factures/nouvelle?personne={pl}")).await.corps.contains(&format!("Facture : {an}-0015")));
    let (lina, tom) = (facture("Lina").await, facture("Tom").await);
    let vu = n.get(&lina).await.corps;
    assert!(vu.contains(&format!("Facture : {an}-0015")) && vu.contains("Cotisation Judo — ") && vu.contains("/image/1") && vu.contains("#283592"));
    assert!(n.get(&tom).await.corps.contains(&format!("{an}-0016")));
    let r = n.get("/image/1").await;
    assert_eq!(r.code, StatusCode::OK);
    // Le logo changé ne touche pas une facture existante.
    n.post("/reglages/facture", &modele("retirer")).await;
    assert!(n.get(&lina).await.corps.contains("/image/1"));
    assert!(!n.get(&facture("Karim").await).await.corps.contains("/image/"));
    assert!(sqlx::query("DELETE FROM image").execute(&n.db).await.is_err());
    // Une seule page, même avec beaucoup de lignes, de règlements et de mentions.
    let adam = adhesion(&n.db, "Adam").await;
    sqlx::query("INSERT INTO adhesion_ligne (adhesion_id, genre, libelle, centimes) SELECT $1, 'cotisation', 'Ajustement ' || i, 100 FROM generate_series(1, 90) i").bind(adam).execute(&n.db).await.unwrap();
    sqlx::query("UPDATE reglages SET mentions = $1, adresse = $2").bind("Mention légale assez longue\n".repeat(35)).bind("Une ligne\n".repeat(20)).execute(&n.db).await.unwrap();
    for f in [facture("Adam").await, lina, tom] {
        let r = n.get(&format!("{f}/pdf")).await;
        assert!(r.corps.contains("/Count 1\n") || r.corps.contains("/Count 1>>") || r.corps.contains("/Count 1 "), "{f}");
    }
}

#[sqlx::test]
async fn fichier_de_configuration(_: PgPoolOptions, o: PgConnectOptions) {
    let db = restreint(o).await;
    let an: i32 = { let j = auj(); let (a, m): (i32, i32) = (j[..4].parse().unwrap(), j[5..7].parse().unwrap()); if m >= 7 { a } else { a - 1 } };
    let t = |l: i32| serde_json::json!({"cotisation": 215, "reduit": -35, "fratrie": -15, "fratrie_cumulable": true, "pass_sport": -50, "minimum": 0, "licences": {"FFJDA": l}});
    let k = serde_json::json!({"nom": "Club Essai", "adresse": "1 rue A\n99100 Ville", "identifiant": "123", "telephone": "01", "contact": "a@exemple.fr", "lieux": ["Un", "Deux", "Trois", "Quatre"],
        "categories": [["Eveil", 0, 5], ["PréPoussins", 6, 7], ["Poussins", 8, 9], ["Benjamins", 10, 11], ["Minimes", 12, 13], ["Cadets", 14, 16], ["Juniors", 17, 19], ["Séniors", 20, 130]],
        "tarifs": {an.to_string(): t(0), (an + 1).to_string(): t(46)},
        "facture": {"couleur_nom": "#111111", "couleur_titre": "#222222", "couleur_accent": "#333333", "cotisation": "Cotisation Judo", "annee": auj()[..4].parse::<i32>().unwrap(), "dernier_numero": 14}}).to_string();
    demo::remplir_avec(&db, Some(gestion_asso::configuration::lire(&k).unwrap())).await.unwrap();
    // Licence comprise cette saison, à part la suivante. Les paiements fictifs suivent.
    assert_eq!((du(&db, "Tom").await, reste(&db, "Tom").await, du(&db, "Karim").await), (21500, 0, 18000));
    assert_eq!(nombre(&db, "SELECT (prix_licences->>'FFJDA')::bigint FROM saison ORDER BY annee DESC LIMIT 1").await, 4600);
    assert_eq!(nombre(&db, "SELECT count(*) FROM lieu").await, 4);
    // Relancer n'écrase pas un réglage changé à l'écran ; un fichier modifié s'applique ; un fichier faux est refusé en entier.
    sqlx::query("UPDATE reglages SET nom = 'Changé'").execute(&db).await.unwrap();
    let appliquer = async |k: &str| { let (c, e) = gestion_asso::configuration::lire(k).unwrap(); let mut tx = db.begin().await.unwrap(); let r = gestion_asso::configuration::appliquer(&mut tx, &c, &e).await; if r.is_ok() { tx.commit().await.unwrap(); } r };
    assert!(!appliquer(&k).await.unwrap());
    assert!(appliquer(&k.replace("#111111", "red")).await.is_err());
    assert_eq!(nombre(&db, "SELECT count(*) FROM reglages WHERE nom = 'Changé'").await, 1);
    assert!(appliquer(&k.replace("#111111", "#444444")).await.unwrap());
    assert_eq!(nombre(&db, "SELECT count(*) FROM reglages WHERE nom = 'Club Essai'").await, 1);
    // Sur la facture : une ligne par personne, remise comprise, sous l'aspect du fichier.
    let n = Nav::new(&db).comme(sqlx::query_scalar("SELECT id FROM utilisateur").fetch_one(&db).await.unwrap()).await;
    let vu = n.get(&format!("/factures/nouvelle?personne={}", personne(&db, "Karim").await)).await.corps;
    assert!(vu.contains("BENALI Karim") && vu.contains("180,00\u{a0}€") && !vu.contains("Réduction") && !vu.contains("Licence") && vu.contains("-0015"));
}

#[sqlx::test]
async fn encaisser_depuis_la_liste(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    // Une ligne par famille, avec le reste de toute la famille.
    let vu = n.get("/paiements").await.corps;
    assert_eq!(vu.matches(">Roux<").count(), 1);
    assert!(vu.contains("Lina, Adam") || vu.contains("Adam, Lina"));
    assert!(vu.contains("Derniers paiements") && vu.contains("/paiement\"") && !vu.contains("Karim, "));
    // Le menu tient en cinq entrées, même pour l'administrateur.
    let menu = vu.split("<nav").nth(1).unwrap().split("</nav>").next().unwrap();
    assert_eq!(menu.matches("<a ").count(), 5);
    // En lecture seule : aucune saisie possible. Un professeur n'y entre pas.
    let lecture = n.comme(compte(&n.db, Role::Lecture, false).await).await.get("/paiements").await;
    assert!(lecture.code == StatusCode::OK && !lecture.corps.contains("/paiement\"") && !lecture.corps.contains("href=\"/factures\""));
    let prof = n.comme(compte(&n.db, Role::Professeur, false).await).await;
    assert_eq!(prof.get("/paiements").await.code, StatusCode::FORBIDDEN);
    // Tout ce qui a quitté le menu reste accessible depuis « Plus ».
    let plus = n.get("/plus").await.corps;
    for u in ["/validations/licences", "/rappels", "/reinscriptions", "/statistiques", "/exports", "/reglages", "/utilisateurs", "/journal", "/securite"] {
        assert!(plus.contains(&format!("href=\"{u}\"")), "{u}");
    }
}

#[sqlx::test]
async fn compte_bureau_seulement_en_demonstration(_: PgPoolOptions, o: PgConnectOptions) {
    let db = restreint(o).await;
    assert!(demo::compte_bureau(&db).await.is_err(), "jamais dans une vraie base");
    demo::remplir(&db).await.unwrap();
    demo::compte_bureau(&db).await.unwrap();
    demo::compte_bureau(&db).await.unwrap();
    assert_eq!(nombre(&db, "SELECT count(*) FROM utilisateur WHERE role = 'saisie' AND NOT sante").await, 1);
}

#[sqlx::test]
async fn inscription_en_ligne(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let famille = Nav { cookie: String::new(), ..n.clone() };
    let base = |envoi: &'static str| vec![
        ("envoi", envoi), ("responsable_prenom", "Marie"), ("responsable_nom", "Dupont"), ("tel1", "06 39 98 10 99"), ("email", "dupont@exemple.fr"), ("email2", "papa@exemple.fr"), ("adresse", "1 rue Neuve"), ("code_postal", "99100"), ("ville", "Villefictive"), ("lieu", "1"), ("droit_image", "non"), ("image_reseaux", "oui"), ("reglement", "1"),
    ];
    let m = |prenom: &'static str, nom: &'static str, ne: &'static str, sante: &'static str| vec![("prenom", prenom), ("nom", nom), ("naissance", ne), ("sexe", "F"), ("grade", "Blanche"), ("sante", sante), ("pass_code", "")];
    let e1: &'static str = Box::leak("a".repeat(64).into_boxed_str());
    let e2: &'static str = Box::leak("b".repeat(64).into_boxed_str());
    let e3: &'static str = Box::leak("c".repeat(64).into_boxed_str());
    let demandes = async || nombre(&n.db, "SELECT count(*) FROM demande").await;
    // Fermé au départ : rien ne s'affiche ni ne s'enregistre.
    assert!(famille.get("/inscription").await.corps.contains("ne sont pas ouvertes"));
    assert_eq!(famille.post("/inscription", &[base(e1), m("Zoé", "Neuve", "2016-02-03", "")].concat()).await.code, StatusCode::NOT_FOUND);
    assert_eq!(n.post("/reglages/inscription", &[("ouverte", "1"), ("reglement", "http://pas-sur"), ("fin", "")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    n.post("/reglages/inscription", &[("ouverte", "1"), ("reglement", "https://exemple.fr/ri.pdf"), ("fin", "Certificat : https://exemple.fr/depot <b>")]).await;
    let vu = famille.get("/inscription").await.corps;
    assert!(vu.contains("https://exemple.fr/ri.pdf") && !vu.contains("Estimation") && !vu.contains("Accueil"));
    assert_eq!(famille.post("/inscription/tarif", &m("Zoé", "Neuve", "2016-02-03", "")).await.code, StatusCode::NOT_FOUND, "tarif caché par défaut");
    // Erreurs : rien n'est gardé, la saisie revient.
    for (champ, v, attendu) in [("tel1", "", "Il manque"), ("email", "pas-un-mail", "e-mail"), ("naissance", "2090-01-01", "naissance"), ("lieu", "999", "lieu"), ("grade", "Rose", "grade"), ("droit_image", "", "image"), ("image_reseaux", "", "image"), ("envoi", "x", "Rechargez")] {
        let r = famille.post("/inscription", &avec(&[base(e1), m("Zoé", "Neuve", "2016-02-03", "")].concat(), champ, v)).await;
        assert!(r.code == StatusCode::UNPROCESSABLE_ENTITY && r.corps.contains(attendu) && r.corps.contains("Zoé"), "{champ} : {}", r.corps);
    }
    let sans: Vec<_> = [base(e1), m("Zoé", "Neuve", "2016-02-03", "")].concat().into_iter().filter(|x| x.0 != "reglement").collect();
    assert_eq!(famille.post("/inscription", &sans).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(famille.post("/inscription", &[base(e1), m("Zoé", "Neuve", "2016-02-03", ""), vec![("site", "spam")]].concat()).await.corps.contains("envoyée"));
    assert_eq!(demandes().await, 0);
    // Une nouvelle et une ancienne de la même famille, envoyées deux fois.
    let personnes = nombre(&n.db, "SELECT count(*) FROM personne").await;
    let l = [base(e1), m("Zoé", "Dupont", "2016-02-03", "Asthme <i>"), m("LEA", "dupont", "2015-03-12", "")].concat();
    for _ in 0..2 {
        let r = famille.post("/inscription", &l).await;
        assert!(r.code == StatusCode::OK && r.corps.contains("href=\"https://exemple.fr/depot\"") && r.corps.contains("&lt;b&gt;") && !r.corps.contains("déjà"), "{}", r.corps);
    }
    assert_eq!((demandes().await, nombre(&n.db, "SELECT count(*) FROM personne").await), (1, personnes), "rien n'entre sans validation");
    let d = nombre(&n.db, "SELECT id FROM demande").await;
    let url = format!("/demandes/{d}");
    assert!(n.get("/").await.corps.contains("Inscriptions à valider"));
    let vu = n.get(&url).await.corps;
    assert!(vu.contains("Asthme &lt;i&gt;") && vu.contains("Déjà inscrit cette saison") && vu.contains("Coordonnées qui seront remplacées"));
    // Sans le droit santé : la présence est signalée, pas le contenu. Le professeur n'y accède pas.
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    let vu = saisie.get(&url).await.corps;
    assert!(vu.contains("lecture réservée") && !vu.contains("Asthme"));
    assert_eq!(n.comme(compte(&n.db, Role::Professeur, false).await).await.get("/demandes").await.code, StatusCode::FORBIDDEN);
    // Léa est déjà inscrite : tout ou rien, la nouvelle n'est pas créée seule.
    let fam: String = sqlx::query_scalar("SELECT famille_id::text FROM personne WHERE prenom = 'Léa'").fetch_one(&n.db).await.unwrap();
    let lea = personne(&n.db, "Léa").await.to_string();
    let r = saisie.post(&format!("{url}/accepter"), &[("choix", "nouveau"), ("choix", lea.as_str()), ("famille", fam.as_str())]).await;
    assert!(r.code == StatusCode::UNPROCESSABLE_ENTITY && r.corps.contains("déjà inscrite"));
    let tom = personne(&n.db, "Tom").await.to_string();
    assert!(saisie.post(&format!("{url}/accepter"), &[("choix", tom.as_str()), ("choix", "non"), ("famille", fam.as_str())]).await.corps.contains("autre famille"));
    assert_eq!(saisie.post(&format!("{url}/accepter"), &[("choix", "non"), ("choix", "non"), ("famille", "")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM personne").await, personnes);
    assert_eq!(saisie.post(&format!("{url}/accepter"), &[("choix", "nouveau"), ("choix", "non"), ("famille", fam.as_str())]).await.vers, "/demandes?m=acceptee");
    // Même famille, remise fratrie, santé rangée à sa place, demande vidée.
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM adhesion a JOIN personne p ON p.id = a.personne_id WHERE p.prenom = 'Zoé' AND NOT a.droit_image AND a.image_reseaux").await, 1, "deux accords indépendants");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM personne WHERE famille_id = (SELECT famille_id FROM personne WHERE prenom = 'Zoé')").await, 3);
    assert_eq!(du(&n.db, "Zoé").await, 21500 - 1500 + 4000);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM sante s JOIN personne p ON p.id = s.personne_id WHERE p.prenom = 'Zoé' AND s.texte LIKE 'Asthme%'").await, 1);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM famille WHERE tel1 = '06 39 98 10 99' AND email2 = 'papa@exemple.fr'").await, 1);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM demande WHERE contenu = '{}' AND etat = 'acceptee'").await, 1);
    assert_eq!(saisie.post(&format!("{url}/accepter"), &[("choix", "nouveau"), ("choix", "non")]).await.code, StatusCode::NOT_FOUND, "une seule fois");
    // Une ancienne adhérente retrouve sa fiche.
    let l = avec(&avec(&[base(e2), m("Jade", "Fournier", "2014-06-11", "")].concat(), "email", "nouveau@exemple.fr"), "responsable_nom", "Fournier");
    assert_eq!(famille.post("/inscription", &l).await.code, StatusCode::OK);
    let d2 = nombre(&n.db, "SELECT max(id) FROM demande").await;
    assert!(n.get(&format!("/demandes/{d2}")).await.corps.contains("Déjà connu"));
    let jade = personne(&n.db, "Jade").await.to_string();
    assert_eq!(n.post(&format!("/demandes/{d2}/accepter"), &[("choix", jade.as_str()), ("famille", "")]).await.vers, "/demandes?m=acceptee");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM adhesion WHERE personne_id = (SELECT id FROM personne WHERE prenom = 'Jade')").await, 2);
    // Refus : informations effacées, adhérents intacts.
    famille.post("/inscription", &avec(&[base(e3), m("Spam", "Spam", "2014-06-11", "")].concat(), "email", "spam@exemple.fr")).await;
    let d3 = nombre(&n.db, "SELECT max(id) FROM demande").await;
    assert_eq!(n.post(&format!("/demandes/{d3}/refuser"), &[]).await.vers, "/demandes?m=refusee");
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM demande WHERE contenu::text LIKE '%Spam%'").await, 0);
    assert!(n.get("/journal").await.corps.contains("Demande d'inscription refusée") || n.get("/journal").await.corps.contains("Demande d&#39;inscription refusée"));
}

/// Dépôt d'un fichier, comme le navigateur.
async fn deposer(n: &Nav, url: &str, qui: &str, nature: &str, fichier: &[u8]) -> Reponse {
    let mut c = format!("--LIM\r\ncontent-disposition: form-data; name=\"qui\"\r\n\r\n{qui}\r\n--LIM\r\ncontent-disposition: form-data; name=\"nature\"\r\n\r\n{nature}\r\n--LIM\r\ncontent-disposition: form-data; name=\"fichier\"; filename=\"<b>.pdf\"\r\ncontent-type: text/html\r\n\r\n").into_bytes();
    c.extend_from_slice(fichier);
    c.extend_from_slice(b"\r\n--LIM--\r\n");
    let r = Request::post(url).header("origin", "https://club.test").header("host", "club.test").header("cookie", &n.cookie).header("content-type", "multipart/form-data; boundary=LIM").body(Body::from(c)).unwrap();
    let r = n.app.clone().oneshot(r).await.unwrap();
    let vers = r.headers().get("hx-redirect").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
    let code = r.status();
    Reponse { code, vers, cookie: None, corps: String::from_utf8_lossy(&r.into_body().collect().await.unwrap().to_bytes()).into_owned() }
}
fn lien_de(corps: &str) -> String {
    let i = corps.find("/depot/").expect("lien de dépôt");
    corps[i..i + 7 + 64].to_string()
}
const PDF: &[u8] = b"%PDF-1.4 certificat";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0 photo";

#[sqlx::test]
async fn certificat_depose_par_la_famille(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let famille = Nav { cookie: String::new(), ..n.clone() };
    let id: i64 = sqlx::query_scalar("SELECT personne_id FROM adhesion WHERE doc_type IS NULL ORDER BY id LIMIT 1").fetch_one(&n.db).await.unwrap();
    let qui = id.to_string();
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    let lien = lien_de(&saisie.post(&format!("/adherents/{id}/lien"), &[]).await.corps);
    let nb = async || nombre(&n.db, "SELECT count(*) FROM document").await;
    // Refusés : mauvais lien, autre famille, autre type, vide, trop lourd, nature inventée.
    assert_eq!(famille.get(&format!("/depot/{}", "0".repeat(64))).await.code, StatusCode::NOT_FOUND);
    assert_eq!(deposer(&famille, "/depot/x", &qui, "Certificat", PDF).await.code, StatusCode::NOT_FOUND);
    let autre: i64 = sqlx::query_scalar("SELECT id FROM personne WHERE famille_id <> (SELECT famille_id FROM personne WHERE id = $1) LIMIT 1").bind(id).fetch_one(&n.db).await.unwrap();
    assert_eq!(deposer(&famille, &lien, &autre.to_string(), "Certificat", PDF).await.code, StatusCode::NOT_FOUND);
    let gros = [PDF, &vec![b'a'; 9 * 1024 * 1024]].concat();
    for (f, nature, attendu) in [(&b"<html>"[..], "Certificat", "type de fichier"), (b"", "Certificat", "Choisissez"), (&gros, "Certificat", "trop lourd"), (PDF, "Autre", "certificat ou")] {
        let r = deposer(&famille, &lien, &qui, nature, f).await;
        assert!(r.code == StatusCode::UNPROCESSABLE_ENTITY && r.corps.contains(attendu), "{attendu} : {} {}", r.code, r.corps);
    }
    assert_eq!(nb().await, 0);
    // Accepté : en attente, le dossier n'est pas encore en règle, et la famille n'est plus relancée.
    let r = deposer(&famille, &lien, &qui, "Attestation", JPEG).await;
    assert!(r.code == StatusCode::OK && r.corps.contains("Document déposé"), "{}", r.corps);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'document_depose' AND auteur_id IS NULL").await, 1);
    let dossier = format!("/adherents/{id}?onglet=dossier");
    assert!(n.get(&dossier).await.corps.contains("À vérifier") && n.get("/").await.corps.contains("Certificats à vérifier"));
    assert!(n.get("/validations/documents").await.corps.contains("Déposés en ligne"));
    let doc = nombre(&n.db, "SELECT id FROM document").await;
    // Lecture réservée et tracée.
    for u in [format!("/documents/{doc}"), format!("/documents/{doc}/voir"), format!("/adherents/{id}/documents")] {
        assert_eq!(saisie.get(&u).await.code, StatusCode::FORBIDDEN, "{u}");
        assert_eq!(famille.get(&u).await.vers, "/connexion");
    }
    assert!(!saisie.get(&dossier).await.corps.contains(&format!("/documents/{doc}")));
    for _ in 0..2 {
        let r = n.app.clone().oneshot(Request::get(format!("/documents/{doc}")).header("cookie", &n.cookie).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!((r.headers()["content-type"].as_bytes(), r.headers()["cache-control"].as_bytes()), (&b"image/jpeg"[..], &b"no-store"[..]));
        assert_eq!(&r.into_body().collect().await.unwrap().to_bytes()[..], JPEG);
    }
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM journal WHERE action = 'consultation' AND objet = 'documents'").await, 1);
    // Une page ajoutée pendant la vérification n'est pas acceptée sans avoir été vue.
    deposer(&famille, &lien, &qui, "Attestation", PDF).await;
    let url = format!("/adherents/{id}/documents");
    let d = doc.to_string();
    assert!(n.post(&url, &[("ids", &d), ("nature", "Certificat")]).await.vers.ends_with("m=document"));
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM document WHERE etat = 'attente'").await, 1);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM adhesion WHERE doc_type = 'Certificat' AND doc_le = current_date").await, 1);
    let vu = famille.get(&lien).await.corps;
    assert!(vu.contains("reçu et vérifié") && !vu.contains("/documents/"));
    assert_eq!(deposer(&famille, &lien, &qui, "Certificat", PDF).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    // Validation retirée : tout est à revoir ; refuser efface.
    let adh = adhesion_de(&n.db, id).await;
    n.post("/validations/documents/retirer", &[("ids", &adh)]).await;
    let ids: Vec<String> = sqlx::query_scalar("SELECT id::text FROM document WHERE etat = 'attente' ORDER BY id").fetch_all(&n.db).await.unwrap();
    assert_eq!(ids.len(), 2);
    assert!(n.post(&format!("{url}/refuser"), &[("ids", &ids[0]), ("ids", &ids[1])]).await.vers.ends_with("m=doc_refuse"));
    assert_eq!(nb().await, 0);
    // Le bureau ajoute lui-même : reçu tout de suite, puis conservé jusqu'à ce qu'on l'efface.
    assert!(deposer(&saisie, &format!("/adherents/{id}/document"), "", "Certificat", PDF).await.vers.ends_with("m=document"));
    assert!(n.get(&dossier).await.corps.contains("Certificat reçu"));
    let doc = nombre(&n.db, "SELECT id FROM document").await;
    assert_eq!(saisie.post(&format!("/documents/{doc}/supprimer"), &[]).await.code, StatusCode::FORBIDDEN);
    assert!(n.post(&format!("/documents/{doc}/supprimer"), &[]).await.vers.ends_with("m=doc_efface"));
    // Lien expiré.
    sqlx::query("DELETE FROM lien_depot").execute(&n.db).await.unwrap();
    assert!(famille.get(&lien).await.corps.contains("plus valable"));
}
async fn adhesion_de(db: &PgPool, personne: i64) -> String {
    sqlx::query_scalar("SELECT id::text FROM adhesion WHERE personne_id = $1 ORDER BY id DESC LIMIT 1").bind(personne).fetch_one(db).await.unwrap()
}

#[sqlx::test]
async fn certificat_depose_avec_la_demande(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let famille = Nav { cookie: String::new(), ..n.clone() };
    n.post("/reglages/inscription", &[("ouverte", "1"), ("reglement", ""), ("fin", "")]).await;
    let demander = async |lettre: &str| {
        let envoi = lettre.repeat(64);
        let mut l = vec![("envoi", envoi.as_str()), ("responsable_prenom", "Ana"), ("responsable_nom", "Neuve"), ("tel1", "06 39 98 10 77"), ("email", "neuve@exemple.fr"), ("adresse", "1 rue Neuve"), ("code_postal", "99100"), ("ville", "Villefictive"), ("lieu", "1"), ("droit_image", "oui"), ("image_reseaux", "non"), ("reglement", "1")];
        for p in ["Zoé", "Max"] {
            l.extend([("prenom", p), ("nom", "Neuve"), ("naissance", "2016-02-03"), ("sexe", "F"), ("grade", "Blanche"), ("sante", ""), ("pass_code", "")]);
        }
        let r = famille.post("/inscription", &l).await;
        assert_eq!(r.code, StatusCode::OK, "{}", r.corps);
        assert!(!r.corps.contains("data-quitter"), "après l'envoi, plus de « rien n'a été envoyé »");
        lien_de(&r.corps)
    };
    let lien = demander("a").await;
    assert_ne!(lien, demander("a").await, "un renvoi redonne un lien");
    for q in ["0", "1"] {
        assert_eq!(deposer(&famille, &lien, q, "Certificat", PDF).await.code, StatusCode::OK);
    }
    assert_eq!(deposer(&famille, &lien, "2", "Certificat", PDF).await.code, StatusCode::NOT_FOUND);
    let d = nombre(&n.db, "SELECT id FROM demande").await;
    assert!(n.get(&format!("/demandes/{d}")).await.corps.contains("Déposé, 1 fichier"));
    // Max n'est pas retenu : son fichier est effacé. Celui de Zoé la suit, et le lien reste valable.
    n.post(&format!("/demandes/{d}/accepter"), &[("choix", "nouveau"), ("choix", "non"), ("famille", "")]).await;
    let zoe = personne(&n.db, "Zoé").await;
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM document").await, 1);
    assert_eq!(nombre(&n.db, "SELECT personne_id FROM document").await, zoe);
    let vu = famille.get(&lien).await.corps;
    assert!(vu.contains("Zoé") && vu.contains("en cours de vérification") && !vu.contains("Max"));
    // Demande refusée : fichiers et lien disparaissent.
    let lien = demander("b").await;
    deposer(&famille, &lien, "0", "Certificat", PDF).await;
    let d = nombre(&n.db, "SELECT max(id) FROM demande").await;
    n.post(&format!("/demandes/{d}/refuser"), &[]).await;
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM document").await, 1);
    assert_eq!(famille.get(&lien).await.code, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn certificat_par_la_page_publique(o1: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o.clone()).await;
    let famille = Nav { cookie: String::new(), ..n.clone() };
    let deposer = async |prenom: &str, nom: &str, ne: &str, site: &str, f: &[u8]| {
        let mut c = vec![];
        for (k, v) in [("prenom", prenom), ("nom", nom), ("naissance", ne), ("contact", "06 39 98 10 55"), ("site", site), ("nature", "Certificat")] {
            c.extend_from_slice(format!("--LIM\r\ncontent-disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
        }
        c.extend_from_slice(b"--LIM\r\ncontent-disposition: form-data; name=\"fichier\"; filename=\"a\"\r\n\r\n");
        c.extend_from_slice(f);
        c.extend_from_slice(b"\r\n--LIM--\r\n");
        let r = Request::post("/certificat").header("origin", "https://club.test").header("host", "club.test").header("content-type", "multipart/form-data; boundary=LIM").body(Body::from(c)).unwrap();
        let r = famille.app.clone().oneshot(r).await.unwrap();
        (r.status(), String::from_utf8_lossy(&r.into_body().collect().await.unwrap().to_bytes()).into_owned())
    };
    let (id, prenom, nom, ne): (i64, String, String, String) = sqlx::query_as("SELECT p.id, p.prenom, p.nom, p.naissance::text FROM personne p JOIN adhesion a ON a.personne_id = p.id WHERE a.doc_type IS NULL ORDER BY a.id LIMIT 1").fetch_one(&n.db).await.unwrap();
    assert!(famille.get("/certificat").await.corps.contains("Pour qui est ce document"));
    // Refusés, ou ignorés quand c'est un robot.
    assert_eq!(deposer("", &nom, &ne, "", PDF).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(deposer(&prenom, &nom, "2090-01-01", "", PDF).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let r = deposer(&prenom, &nom, &ne, "", b"rien").await;
    assert!(r.0 == StatusCode::UNPROCESSABLE_ENTITY && r.1.contains(&format!("value=\"{prenom}\"")), "la saisie revient");
    assert_eq!(deposer(&prenom, &nom, &ne, "spam", PDF).await.0, StatusCode::OK);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM document").await, 0);
    // Reconnu malgré les majuscules ; inconnu : même réponse, mais rangé à part.
    let connu = deposer(&prenom.to_uppercase(), &nom.to_lowercase(), &ne, "", PDF).await.1;
    let inconnu = deposer("Inconnue", "Autre", &ne, "", PDF).await.1;
    let sans = |t: &str, qui: &str| t.replace(qui, "X");
    assert_eq!(sans(&connu, &format!("{} {}", prenom.to_uppercase(), nom.to_lowercase())), sans(&inconnu, "Inconnue Autre"));
    assert_eq!(nombre(&n.db, "SELECT personne_id FROM document WHERE personne_id IS NOT NULL").await, id);
    let doc = nombre(&n.db, "SELECT id FROM document WHERE declare IS NOT NULL").await;
    let url = format!("/documents/{doc}/rattacher");
    assert!(n.get("/validations/documents").await.corps.contains("Inconnue Autre"));
    let saisie = n.comme(compte(&n.db, Role::Saisie, false).await).await;
    assert!(!saisie.get("/validations/documents").await.corps.contains("Inconnue Autre"));
    assert!(n.get(&url).await.corps.contains("06 39 98 10 55"));
    assert_eq!(n.post(&url, &[("personne", "")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    let q = id.to_string();
    assert!(n.post(&url, &[("personne", &q)]).await.vers.ends_with("m=doc_rattache"));
    assert_eq!(n.post(&url, &[("personne", &q)]).await.code, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM document WHERE personne_id IS NOT NULL AND etat = 'attente'").await, 2);
    // Non rattaché, puis effacé.
    deposer("Inconnue", "Autre", &ne, "", PDF).await;
    let doc = nombre(&n.db, "SELECT id FROM document WHERE declare IS NOT NULL").await;
    assert_eq!(n.post(&format!("/documents/{doc}/supprimer"), &[]).await.vers, "/validations/documents?m=doc_efface");
    // Cinq ans de conservation, réglables.
    let proprio = o1.connect_with(o).await.unwrap();
    sqlx::query("UPDATE document SET depose_le = now() - CASE WHEN id = (SELECT min(id) FROM document) THEN interval '61 months' ELSE interval '59 months' END").execute(&proprio).await.unwrap();
    let etat = Etat { db: n.db.clone(), cookie_sur: true, double_auth: false, courrier: Default::default() };
    assert_eq!(gestion_asso::pages::documents::purger(&etat).await.unwrap(), 1);
    n.post("/reglages/inscription", &[("reglement", ""), ("fin", ""), ("conservation", "3")]).await;
    assert_eq!(gestion_asso::pages::documents::purger(&etat).await.unwrap(), 1);
    // Page fermée dans les réglages.
    assert!(famille.get("/certificat").await.corps.contains("pas ouvert"));
    assert_eq!(deposer(&prenom, &nom, &ne, "", PDF).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn reglement_lu_et_quitter(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let famille = Nav { cookie: String::new(), ..n.clone() };
    assert_eq!(n.post("/reglages/inscription", &[("ouverte", "1"), ("reglement", ""), ("fin", ""), ("site", "javascript:alert(1)")]).await.code, StatusCode::UNPROCESSABLE_ENTITY);
    n.post("/reglages/inscription", &[("ouverte", "1"), ("depot", "1"), ("reglement", ""), ("fin", ""), ("site", "https://club.exemple.fr"), ("reglement_texte", "Article 1\n<b>Respect</b>")]).await;
    let vu = famille.get("/inscription").await.corps;
    assert!(vu.contains("Article 1") && vu.contains("&lt;b&gt;Respect") && vu.contains("/inscription/quitter") && vu.contains("/certificat") && vu.contains("Réseaux sociaux"));
    assert!(famille.get("/inscription/quitter").await.corps.contains("Rien n'a été envoyé"));
    let fin = famille.get("/inscription/quitter?fini=1").await.corps;
    assert!(fin.contains("terminé") && fin.contains("https://club.exemple.fr"));
}

#[sqlx::test]
async fn montant_du_ajuste(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    // Quelqu'un qui n'a encore rien payé.
    let (id, adh, du): (i64, i64, i64) = sqlx::query_as("SELECT a.personne_id, a.id, (SELECT sum(centimes)::bigint FROM adhesion_ligne WHERE adhesion_id = a.id) FROM adhesion a WHERE a.saison_id = (SELECT saison_id FROM reglages) AND NOT EXISTS (SELECT 1 FROM affectation WHERE adhesion_id = a.id) ORDER BY a.id LIMIT 1").fetch_one(&n.db).await.unwrap();
    let url = format!("/adherents/{id}/montant");
    let total = format!("SELECT sum(centimes)::bigint FROM adhesion_ligne WHERE adhesion_id = {adh}");
    let (avant, normal) = (du.to_string(), format!("{}", du / 100));
    for (av, m, motif, attendu) in [(&avant, "200", "", "motif"), (&avant, "-5", "x", "montant"), (&avant, "abc", "x", "montant"), (&"1".to_string(), "200", "x", "entre-temps")] {
        let r = n.post(&url, &[("avant", av), ("montant", m), ("motif", motif)]).await;
        assert!(r.code == StatusCode::UNPROCESSABLE_ENTITY && r.corps.contains(attendu), "{attendu}");
    }
    assert_eq!(nombre(&n.db, &total).await, du);
    let motif = "geste <commercial>";
    assert!(n.post(&url, &[("avant", &avant), ("montant", "150,50"), ("motif", motif)]).await.vers.contains("m=ajuste"));
    assert_eq!(nombre(&n.db, &total).await, 15050);
    let fiche = n.get(&format!("/adherents/{id}?onglet=paiements")).await.corps;
    assert!(fiche.contains("Ajustement : geste &lt;commercial&gt;"));
    assert!(n.get("/journal").await.corps.contains("Montant dû modifié"));
    // Le recalcul des tarifs garde l'ajustement ; un second remplace le premier.
    n.post(&format!("/adherents/{id}/recalculer"), &[]).await;
    assert_eq!(nombre(&n.db, &total).await, 15050);
    n.post(&url, &[("avant", "15050"), ("montant", "100"), ("motif", motif)]).await;
    assert_eq!(nombre(&n.db, &total).await, 10000);
    // Le motif reste interne : ni dans l'aperçu de la facture, ni dans la facture figée.
    let f = n.get(&format!("/factures/nouvelle?personne={id}")).await;
    assert!(!f.corps.contains("commercial"));
    // Tarif normal : l'ajustement disparaît, sans motif à donner.
    n.post(&url, &[("avant", "10000"), ("montant", &normal), ("motif", "")]).await;
    assert_eq!(nombre(&n.db, &total).await, du);
    assert_eq!(nombre(&n.db, "SELECT count(*) FROM adhesion_ligne WHERE genre = 'ajustement'").await, 0);
    let lecture = n.comme(compte(&n.db, Role::Lecture, false).await).await;
    assert_eq!(lecture.get(&url).await.code, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn formulaire_integrable_par_le_site_du_club(_: PgPoolOptions, o: PgConnectOptions) {
    let n = pret(o).await;
    let cadre = async |url: &str| {
        let r = n.app.clone().oneshot(Request::get(url).header("cookie", &n.cookie).body(Body::empty()).unwrap()).await.unwrap();
        let c = r.headers()["content-security-policy"].to_str().unwrap().to_string();
        assert!(c.contains("script-src 'self'") && r.headers().contains_key("x-content-type-options"));
        c.split("frame-ancestors ").nth(1).unwrap().to_string()
    };
    assert_eq!(cadre("/inscription").await, "'none'", "sans site réglé");
    assert!(n.get("/demandes").await.corps.contains("Inscriptions en ligne"));
    n.post("/reglages/inscription", &[("ouverte", "1"), ("depot", "1"), ("reglement", ""), ("fin", ""), ("site", "https://www.Club.exemple.fr/accueil")]).await;
    for u in ["/inscription", "/certificat", "/inscription/quitter?fini=1"] {
        assert_eq!(cadre(u).await, "https://club.exemple.fr https://www.club.exemple.fr", "{u}");
    }
    for u in ["/", "/adherents", "/connexion", "/depot/x", "/paiements"] {
        assert_eq!(cadre(u).await, "'none'", "{u}");
    }
    let page = n.get("/demandes").await.corps;
    assert!(page.contains("&lt;iframe src=") && page.contains("/static/integrer.js"));
    for s in ["https://a.fr; script-src *", "https://a.fr'", "http://a.fr", "https://", "https://é.fr"] {
        assert_eq!(gestion_asso::auth::origines(s), None, "{s}");
    }
}
