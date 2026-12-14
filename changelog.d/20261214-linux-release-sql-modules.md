---
area: build
type: fixed
audience: maintainers
title: Linux release builds collect module SQL past plain files
---
A Linux release build no longer stops with "Not a directory" when the core's modules folder holds plain files such as CMakeLists.txt; only module folders are searched for SQL.
