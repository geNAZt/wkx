CREATE TABLE IF NOT EXISTS device_com_object_flags (
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    com_object_ref_id TEXT NOT NULL,
    communication INTEGER,
    read_flag INTEGER,
    write_flag INTEGER,
    transmit_flag INTEGER,
    update_flag INTEGER,
    read_on_init_flag INTEGER,
    PRIMARY KEY (device_id, com_object_ref_id)
);
