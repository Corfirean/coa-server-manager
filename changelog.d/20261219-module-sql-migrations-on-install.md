---
area: manager
type: fixed
audience: admins
title: Confirming module SQL migrations now applies them to the database
---
Installing a module after confirming the SQL review now runs its packaged SQL files against the server database with an automatic backup and idempotent tracking in `coa_manager_migrations`, instead of skipping them and reporting success.
