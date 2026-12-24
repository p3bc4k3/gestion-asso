# Gestion d'association

Adhérents, familles, tarifs, paiements, chèques, cautions, factures, rappels, licences, certificats, présences et réinscriptions, depuis un téléphone ou un ordinateur.
Une installation par association : chacune garde ses données chez elle.

> **Version 0.10, à essayer avec des données fictives.**

## Essayer avec des données fictives

Il faut [Docker](https://docs.docker.com/engine/install/).

**Windows** : installer Docker Desktop, puis double-cliquer sur `Essayer.cmd`. `Recommencer.cmd` efface l'essai et repart de données fictives neuves.

**Linux** :

```bash
cp .env.example .env
sed -i "s/^MOT_DE_PASSE_BASE=.*/MOT_DE_PASSE_BASE=$(openssl rand -hex 24)/; s/^ESSAI_LOCAL=.*/ESSAI_LOCAL=1/" .env
docker compose up -d --build base
docker compose run --rm app gestion-asso demo
docker compose up -d
```

Ouvrir http://localhost:8080 et se connecter avec `demo@exemple.fr` / `demonstration-locale`.
La première construction prend plusieurs minutes.

Pour tout effacer après l'essai : `docker compose down -v` (supprime la base).

## Installer pour une association

1. Créer `.env` comme ci-dessus, avec `ESSAI_LOCAL=0`.
2. Lancer `docker compose up -d --build`.
3. Mettre un proxy HTTPS (Caddy, Nginx Proxy Manager, tunnel Cloudflare…) devant `127.0.0.1:8080`. Il doit transmettre l'en-tête `Host` d'origine. Sans HTTPS, la connexion ne fonctionne pas : c'est voulu.
4. Lire le code d'installation : `docker compose logs app`.
5. Ouvrir le site et suivre la page d'installation.

La base de données n'est jamais accessible de l'extérieur.

## Rôles

| Rôle | Peut faire |
|---|---|
| Administrateur | Tout, dont les comptes, les tarifs et le journal |
| Trésorier | Adhérents, licences, certificats, paiements, factures, dépôt et rejet des chèques |
| Saisie | Adhérents, licences, certificats, présences ; enregistrer et annuler un paiement ; factures et avoirs |
| Lecture | Consulter |
| Professeur | Faire l'appel, voir téléphone et santé des participants |

Les informations de santé sont réservées aux administrateurs et aux comptes « Saisie » autorisés, et aux professeurs pour l'appel ; chaque consultation est notée au journal.

## Sauvegarder et restaurer

Une copie est faite chaque jour dans `sauvegardes/`, et les 30 dernières sont gardées. Elles sont sur la même machine et ne sont pas chiffrées : il en faut une ailleurs.

### Inscription en ligne

*Plus > Inscriptions en ligne* : ouvrir le formulaire, copier son lien ou afficher son QR code. Les familles remplissent la page `/inscription`, sans compte. Le bureau vérifie chaque demande avant qu'elle entre dans les adhérents ; les fiches déjà connues sont proposées. Une fois traitée, la demande est vidée de ses informations.

### Intégrer le formulaire au site de l'association

1. Dans *Plus > Inscriptions en ligne > Régler le formulaire*, indiquez l'adresse du site (`https://…`). Seul ce site pourra afficher le formulaire dans une de ses pages.
2. Copiez le code proposé (*Intégrer au site du club*) dans la page du site.

Le cadre s'adapte à la hauteur du formulaire grâce au petit script fourni ; sans lui, tout fonctionne, avec la hauteur fixe du cadre. Le logiciel doit être accessible en HTTPS. Seules les pages publiques d'inscription et de dépôt sont intégrables, jamais l'espace du bureau.

### Certificats et attestations

La page publique `/certificat` sert à tout le monde : la famille indique le pratiquant et sa date de naissance. S'il est reconnu, le document arrive dans sa fiche ; sinon le bureau le rattache. La page ne dit jamais si une personne est connue.

La famille peut aussi déposer une photo ou un PDF (8 Mo au plus) depuis un lien personnel, sans compte : à la fin de l'inscription, dans l'e-mail de rappel, ou avec *Lien de dépôt pour la famille* dans la fiche. Le lien dure 60 jours et ne permet pas de relire les documents. Le bureau vérifie, puis accepte ou refuse ; un document refusé est effacé.

Les fichiers sont gardés dans la base, donc dans les sauvegardes, d'une saison à l'autre, pendant 5 ans (durée réglable dans *Plus > Inscriptions en ligne*), puis effacés automatiquement. On peut les effacer avant depuis la fiche. Un fichier effacé reste dans les anciennes sauvegardes tant qu'elles existent. Seuls les comptes autorisés à voir la santé peuvent les ouvrir, et chaque lecture est notée au journal.

### Faire essayer à distance

`Partager.cmd` (Windows) donne un lien temporaire vers l'essai de votre ordinateur, par un tunnel gratuit de Cloudflare. Seules les adresses e-mail indiquées peuvent entrer, avec un code reçu par e-mail. Le lien change à chaque fois et s'arrête avec Entrée. À réserver aux données fictives.

### Présentation des factures

*Réglages > Factures > Logo, couleurs et numérotation* : logo, tampon, trois couleurs, nom de la cotisation, et dernier numéro déjà utilisé dans l'année pour continuer la suite d'un autre outil. Ces réglages peuvent aussi venir d'un fichier `prive/association.json`, lu par le lanceur d'essai ou par `docker compose run --rm -T app gestion-asso configurer < prive/association.json`. Une facture tient toujours sur une page et garde la présentation du jour de sa création.

### Copie chiffrée sur un NAS

1. Sur le NAS, créer un partage et un compte réservés à cet usage. Activer les instantanés ou la corbeille du partage si le NAS le permet.
   Sur un Synology : *Panneau de configuration > Dossier partagé > Créer* (corbeille activée), puis *Utilisateur et groupe > Créer* avec lecture/écriture sur ce seul dossier, enfin *Services de fichiers > SMB > Activer*. Dans `COPIE_NAS`, mettre l'adresse IP du NAS plutôt que son nom, qu'un conteneur ne sait en général pas retrouver ; la réserver dans la box pour qu'elle ne change pas.
2. Créer la paire de clés :
   ```bash
   docker compose build sauvegarde
   docker compose run --rm --no-deps --entrypoint age-keygen sauvegarde
   ```
3. Garder **tout ce qui s'affiche** dans un gestionnaire de mots de passe, et sur papier hors de chez vous. **Sans la clé privée (`AGE-SECRET-KEY-…`), les copies du NAS sont illisibles, sans aucun recours.**
4. Mettre la clé publique (`age1…`) et les réglages du NAS dans les lignes `COPIE_…` de `.env`.
5. Vérifier, puis lancer :
   ```bash
   docker compose run --rm sauvegarde nas
   docker compose up -d
   ```

Réglages affiche la date de la dernière copie, et l'accueil prévient les administrateurs si elle a plus de 36 heures.
Un NAS dans le même bâtiment protège d'une panne de disque, pas d'un incendie ni d'un vol.

### Restaurer

```bash
outils/restaurer.sh sauvegardes/gestion-AAAA-MM-JJ-HHMMSS.dump
```

Depuis le NAS : copier le fichier `.dump.age` dans `sauvegardes/`, mettre la clé privée dans un fichier, puis :

```bash
outils/restaurer.sh sauvegardes/gestion-AAAA-MM-JJ-HHMMSS.dump.age cle-privee.txt
rm cle-privee.txt
```

Faire l'essai au moins une fois avant d'en avoir besoin.

## Envoyer des e-mails

1. Remplir les lignes `SMTP_…` du fichier `.env` avec les réglages de votre messagerie.
2. Lancer `docker compose up -d`.
3. Dans Réglages > E-mails, envoyer un test. Même avec `ESSAI_LOCAL=1`, ce test peut partir, mais seulement vers l'adresse d'envoi elle-même.

Avec Gmail : serveur `smtp.gmail.com`, port `587`. Activer la validation en deux étapes du compte (https://myaccount.google.com/security), puis créer un mot de passe d'application (https://myaccount.google.com/apppasswords). Un compte gratuit envoie environ 500 e-mails par jour.
Tant que `ESSAI_LOCAL=1`, les e-mails sont préparés et affichés, mais aucun ne part.

## Mettre à jour

```bash
docker compose exec sauvegarde bash /sauvegarder.sh une-fois
git pull && docker compose up -d --build
```

La structure de la base se met à jour au démarrage.

## Double authentification

Obligatoire pour les administrateurs et le trésorier, facultative pour les autres (Plus > Sécurité), et jamais imposée avec `ESSAI_LOCAL=1`.
Téléphone perdu : utiliser un code de secours, ou demander à un autre administrateur de la réinitialiser depuis Comptes.

## Mot de passe oublié

Un administrateur crée un nouveau lien depuis Comptes. S'il n'y en a plus aucun qui puisse se connecter :

```bash
docker compose exec app gestion-asso acces adresse@exemple.fr
```

Cette commande retire aussi la double authentification du compte, à refaire à la connexion.

## Développer

Rust 1.85 ou plus récent et PostgreSQL 16. Le compte de `DATABASE_URL` doit pouvoir créer des bases et des rôles (tests).

```bash
export DATABASE_URL=postgres://dev:dev@localhost/dev ESSAI_LOCAL=1
cargo test
cargo run -- demo && cargo run
```

Les PDF utilisent la police Roboto (licence OFL, dans `polices/`).

Fourni sans garantie ni assistance.
