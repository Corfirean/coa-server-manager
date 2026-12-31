---
area: manager
type: fixed
audience: admins
title: Background update checks no longer block module management
---
Automatic update checks now run every 30 minutes and only compare the installed version with the latest signed manifest, without holding the maintenance lock or hashing every server file. Manual checks and applying updates still verify all files.
