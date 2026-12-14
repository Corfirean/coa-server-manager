---
area: manager
type: fixed
audience: admins
title: Linux release builds no longer stop on two file-system differences
---
A Linux release build no longer stops with "Not a directory" when the core's modules folder holds plain files such as CMakeLists.txt, and writing a file given by a bare name (such as a channel pointer) no longer fails with "No such file or directory".
