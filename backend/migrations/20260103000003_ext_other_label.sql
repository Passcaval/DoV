-- Rename legacy '无扩展名' (ext:__NONE__) to '其他' (ext:__OTHER__)
UPDATE categories
SET name = '其他', system_key = 'ext:__OTHER__'
WHERE system_key = 'ext:__NONE__';
