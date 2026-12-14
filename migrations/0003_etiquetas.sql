-- Etiquetas por cuenta. «Favoritos» (fija = 1) existe en todas las cuentas.
CREATE TABLE etiquetas (
    id INTEGER PRIMARY KEY,
    usuario_id INTEGER NOT NULL REFERENCES usuarios(id) ON DELETE CASCADE,
    nombre TEXT NOT NULL,
    fija INTEGER NOT NULL DEFAULT 0,
    creada INTEGER NOT NULL
);
CREATE UNIQUE INDEX etiquetas_nombre ON etiquetas(usuario_id, nombre COLLATE NOCASE);

CREATE TABLE anime_etiquetas (
    etiqueta_id INTEGER NOT NULL REFERENCES etiquetas(id) ON DELETE CASCADE,
    titulo TEXT NOT NULL,
    desde INTEGER NOT NULL,
    PRIMARY KEY (etiqueta_id, titulo)
);

INSERT INTO etiquetas(usuario_id, nombre, fija, creada)
    SELECT id, 'Favoritos', 1, unixepoch() FROM usuarios;

CREATE TRIGGER usuarios_favoritos AFTER INSERT ON usuarios BEGIN
    INSERT INTO etiquetas(usuario_id, nombre, fija, creada) VALUES (NEW.id, 'Favoritos', 1, unixepoch());
END;
