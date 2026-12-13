CREATE TABLE usuarios (
    id INTEGER PRIMARY KEY,
    nombre TEXT NOT NULL UNIQUE COLLATE NOCASE,
    hash TEXT NOT NULL,
    es_admin INTEGER NOT NULL,
    creado INTEGER NOT NULL
);

CREATE TABLE sesiones (
    token_hash TEXT PRIMARY KEY,
    usuario_id INTEGER NOT NULL REFERENCES usuarios(id) ON DELETE CASCADE,
    csrf TEXT NOT NULL,
    caduca INTEGER NOT NULL
);

CREATE TABLE animes (
    titulo TEXT PRIMARY KEY,
    tipo TEXT,
    total INTEGER,
    estado TEXT,
    portada TEXT,
    sinopsis TEXT,
    comprobado INTEGER,
    metadatos INTEGER,
    nuevo_desde INTEGER,
    nuevo_hasta INTEGER
);

CREATE TABLE seguimientos (
    usuario_id INTEGER NOT NULL REFERENCES usuarios(id) ON DELETE CASCADE,
    titulo TEXT NOT NULL,
    desde INTEGER NOT NULL,
    esperando INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (usuario_id, titulo)
);

CREATE TABLE progreso (
    usuario_id INTEGER NOT NULL REFERENCES usuarios(id) ON DELETE CASCADE,
    titulo TEXT NOT NULL,
    episodio INTEGER NOT NULL,
    segundo REAL NOT NULL,
    duracion REAL NOT NULL,
    visto INTEGER NOT NULL,
    actualizado INTEGER NOT NULL,
    PRIMARY KEY (usuario_id, titulo, episodio)
);

CREATE TABLE episodios_nuevos (
    usuario_id INTEGER NOT NULL REFERENCES usuarios(id) ON DELETE CASCADE,
    titulo TEXT NOT NULL,
    episodio INTEGER NOT NULL,
    detectado INTEGER NOT NULL,
    avisado INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (usuario_id, titulo, episodio)
);
