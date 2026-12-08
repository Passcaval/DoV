-- Built-in Category Support & Automatic Extension-Based Classification Root
ALTER TABLE categories
    ADD COLUMN IF NOT EXISTS is_builtin BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS system_key TEXT UNIQUE;

INSERT INTO categories (parent_id, name, icon, color, sort_order, is_builtin, system_key)
VALUES (NULL, '按扩展名分类', 'layers', '#1B5FD9', -100, TRUE, 'builtin_ext_root')
ON CONFLICT (system_key) DO NOTHING;
