#!/usr/bin/env bash
# Sauvegarde la base au démarrage, puis une fois par jour. « une-fois » : une seule copie, puis arrêt.
set -uo pipefail
umask 077
dossier=${DOSSIER:-/sauvegardes}
copier() {
  local f="$dossier/gestion-$(date +%F-%H%M%S).dump"
  # Le nom définitif n'apparaît que si la copie est complète et lisible.
  if pg_dump -Fc -f "$f.partiel" && pg_restore -l "$f.partiel" > /dev/null; then
    mv "$f.partiel" "$f" && echo "sauvegarde faite : $f"
    ls -1t "$dossier"/gestion-*.dump | tail -n +31 | xargs -r rm --
  else
    rm -f "$f.partiel"; echo "ÉCHEC de la sauvegarde" >&2; return 1
  fi
}
if [ "${1:-}" = une-fois ]; then copier; exit; fi
trap 'exit 0' TERM INT
while true; do
  if copier; then pause=86400; else pause=600; fi
  sleep "$pause" & wait $!
done
