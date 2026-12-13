-- Children first, like the players' migration.
DROP INDEX permission_audit_by_actor;
DROP INDEX permission_audit_by_target;
DROP TABLE permission_audit;
DROP TABLE player_capability;
DROP TABLE player_role;
