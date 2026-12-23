-- Empreinte du dernier fichier de configuration appliqué : le même fichier n'est jamais appliqué deux fois.
ALTER TABLE reglages ADD COLUMN configuration text NOT NULL DEFAULT '';
