-- Graphiques choisis par chaque compte, dans l'ordre. Pas de ligne : le modèle de départ.
CREATE TABLE tableau_stat (
  utilisateur_id bigint PRIMARY KEY REFERENCES utilisateur(id),
  contenu jsonb NOT NULL
);
GRANT SELECT, INSERT, UPDATE, DELETE ON tableau_stat TO gestion_asso_app;
