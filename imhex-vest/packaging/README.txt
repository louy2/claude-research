hexpat
======

An interpreter, linter and termination checker for the ImHex pattern
language, built from https://github.com/louy2/claude-research (imhex-vest).

    hexpat run <pattern> <data> [-I dir]...       evaluate a pattern on a file
    hexpat format -p <pattern> -i <data> -f json  the same, as plcli-style JSON
    hexpat lint <pattern> [data] [-I dir]...      checks for pattern authors
    hexpat termination <pattern> [-I dir]...      does evaluation always end?
    hexpat version                                version and solver in use

Patterns that import the standard library need its directory: -I with the
`includes` directory of https://github.com/WerWolv/ImHex-Patterns.

The Z3 solver
-------------

`lint` and `termination` use the Z3 solver for some of their checks. This
build has Z3 inside. The first time it is needed it is unpacked to

    Linux    $XDG_CACHE_HOME/hexpat, or ~/.cache/hexpat
    macOS    ~/Library/Caches/hexpat
    Windows  %LOCALAPPDATA%\hexpat

(about 25 MB; delete it whenever you like) and run from there. Environment
variables change this:

    HEXPAT_CACHE_DIR=<dir>   unpack there instead
    HEXPAT_Z3=<path>         use this Z3 binary and no other
    HEXPAT_Z3=off            use no solver; fewer things are proven

If the embedded Z3 does not start on your system, a `z3` next to the
hexpat binary or on the PATH is used. `hexpat version` shows which.

macOS
-----

The binary is not signed with a developer certificate. If macOS refuses to
open it after a download with a browser, remove the quarantine mark:

    xattr -d com.apple.quarantine hexpat

Licences
--------

hexpat itself: LICENSE (CC0 1.0). Z3: Z3-LICENSE.txt (MIT). The Rust
crates it is built from: THIRD-PARTY-LICENSES.txt.
