-- Mutes per entry: an issue category can contain several entries (two full
-- filesystems, several Proxmox storages, VMs, …). subject names the entry
-- (the issue's `subject`); '' = the whole category, as before.
ALTER TABLE mutes ADD COLUMN subject TEXT NOT NULL DEFAULT '';
ALTER TABLE mutes DROP CONSTRAINT mutes_server_id_category_key;
ALTER TABLE mutes ADD CONSTRAINT mutes_server_category_subject_key UNIQUE (server_id, category, subject);
