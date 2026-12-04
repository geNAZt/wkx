CREATE TABLE IF NOT EXISTS floor_plans (
    id TEXT PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER,
    height INTEGER,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS floor_plan_pins (
    floor_plan_id TEXT NOT NULL REFERENCES floor_plans(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    x_norm REAL NOT NULL,
    y_norm REAL NOT NULL,
    label TEXT,
    color TEXT,
    PRIMARY KEY (floor_plan_id, device_id)
);
