-- E-mails : préparés ici, envoyés un par un, avec leur résultat.
CREATE TABLE courriel (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  famille_id bigint NOT NULL REFERENCES famille(id),
  genre text NOT NULL CHECK (genre IN ('facture','paiement','certificat','deux')),
  facture_id bigint REFERENCES facture(id),
  destinataire text NOT NULL,
  objet text NOT NULL,
  corps text NOT NULL,
  etat text NOT NULL DEFAULT 'a_envoyer' CHECK (etat IN ('a_envoyer','en_cours','envoye','essai','echec')),
  erreur text NOT NULL DEFAULT '',
  auteur_id bigint NOT NULL REFERENCES utilisateur(id),
  cree_le timestamptz NOT NULL DEFAULT now(),
  envoye_le timestamptz,
  envoi text NOT NULL,
  rang int NOT NULL,
  UNIQUE (envoi, rang),
  CHECK ((genre = 'facture') = (facture_id IS NOT NULL))
);
CREATE INDEX ON courriel (famille_id);
CREATE INDEX ON courriel (facture_id);
CREATE INDEX ON courriel (etat) WHERE etat IN ('a_envoyer','en_cours');

-- Cautions : jamais mêlées au solde de cotisation.
CREATE TABLE caution (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  adhesion_id bigint NOT NULL REFERENCES adhesion(id),
  mode text NOT NULL CHECK (mode IN ('cheque','especes')),
  centimes bigint NOT NULL CHECK (centimes > 0),
  numero text NOT NULL DEFAULT '',
  le date NOT NULL,
  mois date,
  etat text NOT NULL DEFAULT 'gardee' CHECK (etat IN ('gardee','encaissee','rendue','remboursee','annulee')),
  rembourse bigint NOT NULL DEFAULT 0 CHECK (rembourse BETWEEN 0 AND centimes),
  motif text NOT NULL DEFAULT '',
  auteur_id bigint NOT NULL REFERENCES utilisateur(id),
  cree_le timestamptz NOT NULL DEFAULT now(),
  envoi text NOT NULL UNIQUE,
  CHECK (etat <> 'annulee' OR motif <> ''),
  CHECK ((etat = 'remboursee') = (rembourse > 0))
);
CREATE INDEX ON caution (adhesion_id);

GRANT SELECT, INSERT ON courriel, caution TO gestion_asso_app;
GRANT UPDATE (etat, erreur, envoye_le) ON courriel TO gestion_asso_app;
GRANT UPDATE (etat, mois, rembourse, motif) ON caution TO gestion_asso_app;
