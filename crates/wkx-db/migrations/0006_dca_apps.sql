CREATE TABLE IF NOT EXISTS dca_apps (
    app_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    assembly_name TEXT NOT NULL,
    is_64bit_compatible INTEGER NOT NULL DEFAULT 1,
    target_application_ids_json TEXT NOT NULL,
    bound_assemblies_json TEXT NOT NULL DEFAULT '[]',
    icon_png BLOB,
    archive_bytes BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS device_binary_data (
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    data BLOB NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (device_id, name)
);
