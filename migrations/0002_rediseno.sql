ALTER TABLE usuarios ADD COLUMN acento TEXT NOT NULL DEFAULT 'carmesi';

CREATE TABLE para_ver_luego (
    usuario_id INTEGER NOT NULL REFERENCES usuarios(id) ON DELETE CASCADE,
    titulo TEXT NOT NULL,
    desde INTEGER NOT NULL,
    PRIMARY KEY (usuario_id, titulo)
);

ALTER TABLE animes ADD COLUMN generos TEXT;
ALTER TABLE animes ADD COLUMN estudio TEXT;
ALTER TABLE animes ADD COLUMN temporada TEXT;
ALTER TABLE animes ADD COLUMN relacionados TEXT;
ALTER TABLE animes ADD COLUMN recomendados TEXT;

UPDATE animes SET metadatos = NULL;
