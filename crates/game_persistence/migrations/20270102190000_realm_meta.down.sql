-- Undoes 20270102190000_realm_meta.up.sql: each realm is again as its file says. Who is in one keeps the next
-- migration from going down.
DROP TABLE realm_meta;
