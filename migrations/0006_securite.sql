-- Double authentification. « totp » vide : pas activée. « totp_essai » : clé montrée, pas encore confirmée.
ALTER TABLE utilisateur ADD COLUMN totp text, ADD COLUMN totp_essai text, ADD COLUMN totp_pas bigint NOT NULL DEFAULT 0;
ALTER TABLE session ADD COLUMN validee boolean NOT NULL DEFAULT true;
CREATE TABLE code_secours (
  utilisateur_id bigint NOT NULL REFERENCES utilisateur(id),
  empreinte text NOT NULL,
  PRIMARY KEY (utilisateur_id, empreinte)
);
GRANT SELECT, INSERT, DELETE ON code_secours TO gestion_asso_app;

-- Écrite par le service de sauvegarde, lue par l'application pour prévenir en cas de panne.
CREATE TABLE sauvegarde (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  le timestamptz NOT NULL DEFAULT now(),
  locale boolean NOT NULL,
  distante boolean, -- vide : copie extérieure pas configurée
  message text NOT NULL DEFAULT ''
);
GRANT SELECT ON sauvegarde TO gestion_asso_app;
