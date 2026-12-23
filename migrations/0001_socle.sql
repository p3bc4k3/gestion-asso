-- Compte restreint utilisé par l'application une fois la base à jour.
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'gestion_asso_app') THEN
    CREATE ROLE gestion_asso_app NOLOGIN;
  END IF;
EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL;
END $$;
DO $$ BEGIN
  EXECUTE format('GRANT gestion_asso_app TO %I', current_user);
EXCEPTION WHEN OTHERS THEN
  IF NOT pg_has_role(current_user, 'gestion_asso_app', 'MEMBER') THEN RAISE; END IF;
END $$;

CREATE TABLE utilisateur (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nom text NOT NULL CHECK (nom <> ''),
  email text NOT NULL UNIQUE CHECK (email = lower(email)),
  mot_de_passe text,
  role text NOT NULL CHECK (role IN ('professeur','lecture','saisie','tresorier','admin')),
  sante boolean NOT NULL DEFAULT false,
  actif boolean NOT NULL DEFAULT true,
  cree_le timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE invitation (
  empreinte text PRIMARY KEY,
  utilisateur_id bigint NOT NULL UNIQUE REFERENCES utilisateur(id),
  expire_le timestamptz NOT NULL
);
CREATE TABLE session (
  empreinte text PRIMARY KEY,
  utilisateur_id bigint NOT NULL REFERENCES utilisateur(id),
  creee_le timestamptz NOT NULL DEFAULT now(),
  vue_le timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE tentative (
  cle text NOT NULL,
  le timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ON tentative (cle, le);
CREATE TABLE installation (
  id int PRIMARY KEY CHECK (id = 1),
  empreinte text NOT NULL
);

CREATE TABLE journal (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  le timestamptz NOT NULL DEFAULT now(),
  auteur_id bigint REFERENCES utilisateur(id),
  action text NOT NULL,
  objet text NOT NULL,
  objet_id bigint,
  details jsonb NOT NULL DEFAULT '{}'
);
CREATE INDEX ON journal (objet, objet_id);
CREATE FUNCTION journal_fige() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'Le journal ne se modifie pas'; END $$;
CREATE TRIGGER journal_fige BEFORE UPDATE OR DELETE ON journal
  FOR EACH ROW EXECUTE FUNCTION journal_fige();
CREATE TRIGGER journal_non_vide BEFORE TRUNCATE ON journal
  FOR EACH STATEMENT EXECUTE FUNCTION journal_fige();
