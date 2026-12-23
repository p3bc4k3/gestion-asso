#!/usr/bin/env bash
# Remplace toutes les données par celles d'une sauvegarde. Le fichier doit être dans sauvegardes/.
# Usage, depuis le dossier du logiciel :
#   outils/restaurer.sh sauvegardes/gestion-….dump
#   outils/restaurer.sh sauvegardes/gestion-….dump.age cle-privee.txt   (copie chiffrée reprise du NAS)
set -euo pipefail
f=${1:?indiquez le fichier de sauvegarde}
[ "$(dirname "$f")" = sauvegardes ] && [ -s "$f" ] || { echo "fichier introuvable dans sauvegardes/, ou vide : $f" >&2; exit 1; }
if [[ "$f" == *.age ]]; then
  cle=${2:?indiquez le fichier qui contient la clé privée}
  clair="${f%.age}"
  # La clé passe par l'entrée standard : elle n'est écrite ni sur le disque du serveur, ni dans une ligne de commande.
  docker compose exec -T sauvegarde bash -c 'umask 077; age -d -i - -o "$1" "$2"' _ "/sauvegardes/$(basename "$clair")" "/sauvegardes/$(basename "$f")" < "$cle" || { echo "déchiffrement impossible : mauvaise clé ou fichier abîmé" >&2; exit 1; }
  f=$clair
fi
read -rp "Toutes les données actuelles seront remplacées par $f. Tapez OUI : " r
[ "$r" = OUI ] || { echo "Annulé."; exit 1; }
docker compose stop app
docker compose exec -T sauvegarde bash /sauvegarder.sh une-fois
b() { docker compose exec -T base "$@"; }
# Le rôle restreint n'est pas dans la sauvegarde : sur une machine neuve, il faut le créer d'abord.
b psql -q -v ON_ERROR_STOP=1 -U gestion -d gestion -c "DO \$\$ BEGIN CREATE ROLE gestion_asso_app NOLOGIN; EXCEPTION WHEN duplicate_object THEN NULL; END \$\$"
b dropdb -U gestion --if-exists restauration
b createdb -U gestion restauration
b pg_restore -U gestion -d restauration --exit-on-error < <(docker compose exec -T sauvegarde cat "/sauvegardes/$(basename "$f")")
# L'ancienne base n'est écartée qu'une fois la restauration réussie.
b psql -q -v ON_ERROR_STOP=1 -U gestion -d postgres -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'gestion'" -c "DROP DATABASE gestion" -c "ALTER DATABASE restauration RENAME TO gestion" > /dev/null
docker compose start app
echo "Restauration terminée."
