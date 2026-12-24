use axum::extract::{Extension, State};
use axum::response::IntoResponse;
use maud::html;

use super::adherents::{Contexte, auj, inscrits};
use super::paiements::{PAIEMENT, Paiement};
use crate::Etat;
use crate::droits::{Action, Utilisateur};
use crate::erreurs::Resultat;
use crate::metier::euros;
use crate::vues::{choix_theme, Cadre, ic};

/// Pour la supervision : répond seulement si la base répond.
pub async fn sante_service(State(st): State<Etat>) -> Resultat {
    sqlx::query("SELECT 1").execute(&st.db).await?;
    Ok("ok".into_response())
}

pub async fn accueil(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "accueil", None).await?;
    let modif = u.peut(Action::ModifierAdherents);
    let l = if u.peut(Action::VoirAdherents) { inscrits(&st.db, &c).await? } else { vec![] };
    let anciens: i64 = sqlx::query_scalar("SELECT count(*) FROM personne p WHERE NOT EXISTS (SELECT 1 FROM adhesion a WHERE a.personne_id = p.id AND a.saison_id = $1)").bind(c.saison_id).fetch_one(&st.db).await?;
    let cheques: (i64, i64) = sqlx::query_as("SELECT count(*), coalesce(sum(centimes), 0)::bigint FROM reglement WHERE etat = 'recu' AND mois <= $1").bind(auj()).fetch_one(&st.db).await?;
    let demandes = super::inscriptions::en_attente(&st).await?;
    let libres = if u.peut(Action::VoirSante) { super::documents::a_rattacher(&st).await?.len() } else { 0 };
    let annules: Vec<Paiement> = if modif { sqlx::query_as(&format!("{PAIEMENT} WHERE r.etat IN ('annule','rejete') AND r.clos_le > now() - interval '30 days' ORDER BY r.clos_le DESC LIMIT 5")).fetch_all(&st.db).await? } else { vec![] };
    let alerte = if u.peut(Action::Administrer) { super::reglages::alerte_sauvegardes(&st).await? } else { None };
    let ligne = |href: &str, t: &str, d: &str, n: usize| html! { a.r href=(href) { div { strong { (t) } small { (d) } } span.num { (n) } (ic("suite")) } };
    let n = |f: &dyn Fn(&super::adherents::Adherent) -> bool| l.iter().filter(|a| f(a)).count();
    Ok(cadre.page("Accueil", html! {
        h1 { "Bonjour " (u.nom.split_whitespace().next().unwrap_or("")) }
        p.sub { "Saison " (c.saison) }
        @if let Some(a) = &alerte { a.msg.ko.lien href="/reglages" role="alert" { (a) } }
        @if u.peut(Action::VoirAdherents) {
            div.k.esp {
                a href="/adherents" { b { (l.len()) } "adhérent" @if l.len() > 1 { "s" } }
                a href="/adherents?dossier=complet" { b { (n(&|a| a.complet())) } "dossiers complets" }
            }
            h2 { "À faire" }
            div.g {
                (ligne("/adherents?dossier=incomplet", "Dossiers à compléter", "Paiement, certificat ou règlement manquant", n(&|a| !a.complet())))
                (ligne("/paiements", "Paiements à recevoir", &format!("Reste {}", euros(l.iter().map(|a| a.reste().max(0)).sum())), n(&|a| a.reste() > 0)))
                @if modif {
                    @if demandes > 0 { (ligne("/demandes", "Inscriptions à valider", "Reçues en ligne", demandes as usize)) }
                    @let a_voir = n(&|a| a.depose) + libres;
                    @if a_voir > 0 { (ligne("/validations/documents", "Certificats à vérifier", "Déposés en ligne", a_voir)) }
                    (ligne("/cheques", "Chèques à déposer", &format!("Prévus ce mois-ci ou avant, {}", euros(cheques.1)), cheques.0 as usize))
                    (ligne("/validations/licences", "Licences à valider", if c.federations.is_empty() { "Pour la saison" } else { "Par fédération" }, n(&|a| a.licence.is_none())))
                    (ligne("/validations/documents", "Certificats manquants", "Certificat ou attestation", n(&|a| a.doc_type.is_none() && !a.depose)))
                    (ligne("/reinscriptions", "Anciens à réinscrire", "Informations déjà connues", anciens as usize))
                }
            }
            @if !annules.is_empty() {
                h2 { "Annulations récentes" }
                div.g { @for p in &annules { button.r hx-get={"/paiements/" (p.id)} hx-target="#dlg" { div { strong { (p.pour) } small { (p.mode()) ", " (p.clos_par.as_deref().unwrap_or("")) " : " (p.motif) } } span.num.an { (euros(p.centimes)) } } } }
            }
        } @else {
            a.p.esp.bt href="/presences" { "Faire l'appel" }
        }
    }).into_response())
}

pub async fn plus(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    let cadre = Cadre::charger(&st, &u, "plus", None).await?;
    Ok(cadre.page("Plus", html! {
        h1 { "Plus" }
        @for (titre, l) in [
            ("Le club", &[("/demandes", "gens", "Inscriptions en ligne", "Demandes des familles et formulaire", Action::ModifierAdherents), ("/validations/licences", "licence", "Licences et certificats", "Valider ce qui est reçu", Action::ModifierAdherents), ("/rappels", "cloche", "Rappels", "Paiement ou certificat manquant", Action::ModifierAdherents), ("/reinscriptions", "revenir", "Réinscriptions", "Reprendre les anciens adhérents", Action::ModifierAdherents), ("/statistiques", "stats", "Statistiques", "Graphiques et PDF", Action::VoirAdherents), ("/exports", "export", "Exports", "Tableur ou PDF", Action::ModifierAdherents)][..]),
            ("Administration", &[("/reglages", "reglages", "Réglages", "Tarifs, factures, planning, saison", Action::Administrer), ("/utilisateurs", "cle", "Comptes", "Qui peut se connecter, et avec quels droits", Action::Administrer), ("/journal", "journal", "Journal", "Qui a fait quoi", Action::Administrer)][..]),
        ] {
            @if l.iter().any(|x| u.peut(x.4)) {
                h2 { (titre) }
                div.g { @for (h, i, t, d, a) in l { @if u.peut(*a) { a.r href=(h) { span.bl { (ic(i)) } div { strong { (t) } small { (d) } } (ic("suite")) } } } }
            }
        }
        h2 { "Mon compte" }
        div.g {
            div.r { div { strong { (u.nom) } small { (u.email) ", " (u.role.libelle()) } } }
            a.r href="/securite" { span.bl { (ic("cle")) } div { strong { "Sécurité" } small { "Double authentification" } } (ic("suite")) }
        }
        h2 { "Apparence" }
        (choix_theme("plus"))
        p.foot { "Auto suit le réglage de votre appareil. Le choix vaut pour cet appareil seulement." }
        form.esp method="post" action="/deconnexion" { button.t.ko { "Se déconnecter" } }
    }).into_response())
}
