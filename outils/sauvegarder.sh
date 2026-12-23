#!/usr/bin/env bash
# Sauvegarde la base au démarrage, puis une fois par jour, et envoie une copie chiffrée au NAS s'il est configuré.
# « une-fois » : une seule copie locale, puis arrêt. « nas » : vérifie la configuration du NAS.
set -uo pipefail
umask 077
dossier=${DOSSIER:-/sauvegardes}
fichier=""

noter() { # locale(true/false) distante(true/false/NULL) message
  psql -qX -v ON_ERROR_STOP=1 -v l="$1" -v m="$3" > /dev/null 2>&1 <<SQL || echo "résultat non noté dans la base (normal au tout premier démarrage)"
INSERT INTO sauvegarde (locale, distante, message) VALUES (:'l'::boolean, $2, left(:'m', 300));
DELETE FROM sauvegarde WHERE le < now() - interval '90 days';
SQL
}

copier() {
  local f="$dossier/gestion-$(date +%F-%H%M%S).dump"
  # Le nom définitif n'apparaît que si la copie est complète et lisible.
  if pg_dump -Fc -f "$f.partiel" && pg_restore -l "$f.partiel" > /dev/null; then
    mv "$f.partiel" "$f" && echo "sauvegarde faite : $f"
    fichier=$f
    ls -1t "$dossier"/gestion-*.dump | tail -n +31 | xargs -r rm --
  else
    rm -f "$f.partiel"; echo "ÉCHEC de la sauvegarde" >&2; return 1
  fi
}

regler_nas() {
  [[ "${COPIE_CLE:-}" == age1* ]] || { echo "COPIE_CLE manque ou n'est pas une clé publique (elle commence par age1)" >&2; return 1; }
  [ -n "${COPIE_DOSSIER:-}" ] || { echo "COPIE_DOSSIER manque (partage/dossier)" >&2; return 1; }
  export RCLONE_CONFIG=/dev/null RCLONE_CONFIG_NAS_TYPE=smb RCLONE_CONFIG_NAS_HOST="$COPIE_NAS" RCLONE_CONFIG_NAS_PORT="${COPIE_PORT:-445}" RCLONE_CONFIG_NAS_USER="${COPIE_UTILISATEUR:-}"
  RCLONE_CONFIG_NAS_PASS=$(printf %s "${COPIE_MOT_DE_PASSE:-}" | rclone obscure -) || return 1
  export RCLONE_CONFIG_NAS_PASS
  nas="nas:${COPIE_DOSSIER#/}"
  options=(--contimeout 20s --timeout 5m --retries 3 --low-level-retries 3)
}
envoyer() { # fichier local ; le nom sur le NAS se termine par .age
  local t nom taille
  nom=$(basename "$1").age
  t=$(mktemp -d) || return 1
  # Chiffré ici, avant de partir : le NAS ne voit jamais les données en clair.
  if ! age -r "$COPIE_CLE" -o "$t/$nom" "$1"; then rm -rf "$t"; echo "chiffrement impossible" >&2; return 1; fi
  taille=$(stat -c %s "$t/$nom")
  rclone copyto "${options[@]}" "$t/$nom" "$nas/$nom.partiel" && rclone moveto "${options[@]}" "$nas/$nom.partiel" "$nas/$nom"
  local r=$?
  rm -rf "$t"
  [ $r -eq 0 ] || return 1
  [ "$(rclone lsf "${options[@]}" --format s "$nas/$nom")" = "$taille" ] || { echo "la copie sur le NAS est incomplète" >&2; return 1; }
}
copie_nas() {
  local e
  regler_nas || return 1
  envoyer "$fichier" || return 1
  echo "copie chiffrée envoyée au NAS"
  # Ménage seulement après une copie réussie : les 90 dernières restent.
  rclone lsf "${options[@]}" "$nas" --include "gestion-*.dump.age" | sort -r | tail -n +91 | while read -r e; do rclone deletefile "${options[@]}" "$nas/$e"; done
  return 0
}

case "${1:-}" in
  une-fois) copier; exit ;;
  nas)
    [ -n "${COPIE_NAS:-}" ] || { echo "COPIE_NAS est vide dans .env" >&2; exit 1; }
    regler_nas || exit 1
    essai=$(mktemp -d); echo "essai $(date)" > "$essai/gestion-essai"
    if envoyer "$essai/gestion-essai" && rclone deletefile "${options[@]}" "$nas/gestion-essai.age"; then echo "Le NAS répond, l'écriture et l'effacement fonctionnent."; rm -rf "$essai"; exit 0; fi
    rm -rf "$essai"; echo "Le NAS n'est pas utilisable avec ces réglages." >&2; exit 1 ;;
esac

trap 'exit 0' TERM INT
envoye=""
while true; do
  # Une copie locale par jour, pas une par essai : un NAS éteint longtemps ne doit pas chasser les anciennes.
  fichier=$(find "$dossier" -maxdepth 1 -name 'gestion-*.dump' -mmin -1430 | sort | tail -n 1)
  neuf=non
  if [ -z "$fichier" ]; then
    if copier; then neuf=oui; else noter false NULL "la copie locale a échoué"; fi
  fi
  if [ -n "$fichier" ] && [ -n "${COPIE_NAS:-}" ]; then
    if [ "$envoye" != "$fichier" ]; then
      if message=$(copie_nas 2>&1); then
        echo "$message"; envoye=$fichier; noter true true ""
      else
        echo "ÉCHEC de la copie vers le NAS, nouvel essai dans une heure : $message" >&2; noter true false "$message"
      fi
    fi
  elif [ $neuf = oui ]; then
    noter true NULL ""
  fi
  sleep "${PAUSE:-3600}" & wait $!
done
