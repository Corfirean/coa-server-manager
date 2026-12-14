---
area: manager
type: added
audience: admins
title: On Linux the Modules Preview builds modules in a pinned Docker builder image
---
On Linux the Manager compiles modules with clang inside the pinned coa-plugin-builder image, which matches the core's own toolchain. Built modules are .so files. Their ABI fingerprint is read from the ELF file, and their dependencies and host symbols are checked before use.
