ALTER TABLE projects ADD COLUMN knx_project_id TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_projects_knx_project_id ON projects(knx_project_id) WHERE knx_project_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS master_manufacturers (
    id TEXT PRIMARY KEY,
    knx_manufacturer_id INTEGER NOT NULL,
    name TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS master_mask_versions (
    id TEXT PRIMARY KEY,
    mask_version TEXT NOT NULL,
    name TEXT NOT NULL,
    management_model TEXT NOT NULL,
    medium_type_ref_id TEXT
);

CREATE TABLE IF NOT EXISTS master_datapoint_types (
    id TEXT PRIMARY KEY,
    main_number INTEGER NOT NULL,
    sub_number INTEGER,
    dpt_id TEXT,
    name TEXT NOT NULL,
    text TEXT NOT NULL,
    size_in_bit INTEGER
);

CREATE TABLE IF NOT EXISTS catalog_applications (
    id TEXT PRIMARY KEY,
    manufacturer_id TEXT NOT NULL,
    name TEXT NOT NULL,
    mask_version TEXT NOT NULL,
    application_number INTEGER,
    application_version INTEGER,
    load_procedure_style TEXT,
    is_secure_enabled INTEGER NOT NULL DEFAULT 0,
    has_dca_or_plugin INTEGER NOT NULL DEFAULT 0,
    dca_plugin_reason TEXT,
    definition_json TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS catalog_products (
    id TEXT PRIMARY KEY,
    hardware_id TEXT NOT NULL,
    manufacturer_id TEXT NOT NULL,
    order_number TEXT NOT NULL,
    text TEXT NOT NULL,
    default_language TEXT,
    application_program_id TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS topology_areas (
    id TEXT PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    knx_id TEXT NOT NULL,
    address INTEGER NOT NULL,
    name TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS topology_lines (
    id TEXT PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    area_id TEXT NOT NULL REFERENCES topology_areas(id) ON DELETE CASCADE,
    knx_id TEXT NOT NULL,
    address INTEGER NOT NULL,
    name TEXT NOT NULL,
    medium_type_ref_id TEXT
);

CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    line_id TEXT NOT NULL REFERENCES topology_lines(id) ON DELETE CASCADE,
    knx_id TEXT NOT NULL,
    individual_address TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    product_ref_id TEXT,
    hardware2program_ref_id TEXT,
    serial_number TEXT,
    application_program_loaded INTEGER NOT NULL DEFAULT 0,
    communication_part_loaded INTEGER NOT NULL DEFAULT 0,
    parameters_loaded INTEGER NOT NULL DEFAULT 0,
    last_flashed_image_hash TEXT
);

CREATE TABLE IF NOT EXISTS device_parameters (
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    param_ref_id TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (device_id, param_ref_id)
);

CREATE TABLE IF NOT EXISTS group_addresses (
    id TEXT PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    knx_id TEXT NOT NULL,
    address TEXT NOT NULL,
    name TEXT NOT NULL,
    datapoint_type TEXT,
    description TEXT
);

CREATE TABLE IF NOT EXISTS com_object_links (
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    com_object_ref_id TEXT NOT NULL,
    group_address_id TEXT NOT NULL REFERENCES group_addresses(id) ON DELETE CASCADE,
    is_sending INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_id, com_object_ref_id, group_address_id)
);
