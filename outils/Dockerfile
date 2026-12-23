# Service de sauvegarde : PostgreSQL pour copier la base, age pour chiffrer, rclone pour envoyer au NAS.
FROM postgres:16-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends age rclone ca-certificates && rm -rf /var/lib/apt/lists/*
