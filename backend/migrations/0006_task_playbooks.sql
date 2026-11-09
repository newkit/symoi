-- A task's own playbook (edited copy of a built-in one, or a custom
-- playbook). NULL = the built-in playbook of the task kind.
ALTER TABLE tasks ADD COLUMN playbook TEXT;
