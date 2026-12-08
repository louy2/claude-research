# imhex-vest: ImHex pattern language → tree-sitter → vest_lib

A Rust toolchain for the [ImHex pattern language](https://docs.werwolv.net/pattern-language)
(`.hexpat`):

1. **`tree-sitter-hexpat`** – a tree-sitter grammar for the language, with
   Rust bindings. It parses 286 of the 287 files in the
   [ImHex-Patterns](https://github.com/WerWolv/ImHex-Patterns) corpus without
   errors (the last one only parses after macro expansion).
2. **`hexpat`** – a preprocessor, a CST→AST lowering, and an **interpreter**
   whose byte-level decoding is done by [`vest_lib`](https://github.com/secure-foundations/vest)
   combinators (`U8`, `U16Le`, `U32Be`, `Pair`, `RepeatN`, `Varied`, …). It
   evaluates real-world patterns against binary files and produces an
   ImHex-style pattern tree. On the corpus it evaluates 159 of the 177
   patterns that ship with a test fixture (90%).
3. **`hexpat emit-vest`** – a translator from the *declarative* subset of
   hexpat to the **Vest DSL**. The Vest compiler then generates Rust parsers
   and serializers built on `vest_lib` that carry Verus proofs of memory
   safety, panic freedom and parse/serialize round-tripping.
4. **`vest-formats`** – verified parsers for ten popular formats (BMP, GIF,
   PNG, WAV, ELF, tar, ZIP, ICO, QOI, gzip) generated through that pipeline
   from the CC0 patterns in [`formats/`](formats/), with tests showing that
   the verified parser and the interpreter agree on every checked field and
   that the verified serializer reproduces the input bytes.
5. **`hexpat emit-asn1`** – a translator from the same subset to **ASN.1 +
   ACN** for [ASN1SCC](https://github.com/maxime-esa/asn1scc), whose Scala
   backend emits codecs annotated for the Stainless verifier
   ([arXiv:2412.07235](https://arxiv.org/abs/2412.07235)).
   [`asn1-formats/`](asn1-formats/) holds the specs for the ten formats, a
   patch for six ASN1SCC Scala-backend bugs they exposed, a differential test
   of the generated decoders against the interpreter (22 files, every field
   agrees), and the Stainless results: all 12,259 safety VCs of the ten
   formats are valid, and QOI's `decode(encode(v)) == v` is fully proven
   with `--inline-enums`.
6. **`interval-vest`** – root-relative intervals and ranked jumps on top of
   `vest_lib`, the extension of Interval Parsing Grammars that
   directory-based formats need. A Verus-verified driver follows offsets
   found in parsed values, and terminates because every jump goes to a
   lower rank. It accepts a file only if the regions tile it, which makes
   the parse non-malleable. It is instantiated for two strict profiles:
   - ZIP: end record → central directory → local files;
   - Parquet: tail → FileMetaData → chunks, page indexes, bloom filters and
     legacy inline copies. Thrift compact is parsed by a verified codec that
     accepts only the canonical encoding.

   See [`interval-vest/README.md`](interval-vest/README.md).

```
formats/*.hexpat ──tree-sitter──▶ AST ──interpreter (vest_lib primitives)──▶ pattern tree
                                   │
                                   ├──emit-vest──▶ *.vest ──vest compiler──▶ verified Rust (vest_lib)
                                   └──emit-asn1──▶ *.asn + *.acn ──ASN1SCC──▶ Scala for Stainless
```

## Layout

| Path | What |
|---|---|
| `tree-sitter-hexpat/` | grammar (`grammar.js`), generated `src/parser.c`, Rust bindings, `test/corpus` |
| `hexpat/src/preprocess.rs` | `#define` expansion, `#include`, `#ifdef`, `#pragma` |
| `hexpat/src/lower.rs` | tree-sitter CST → `ast.rs` (match ranges, compound assignment, literals) |
| `hexpat/src/reader.rs` | every integer/byte read goes through a `vest_lib` combinator |
| `hexpat/src/interp/` | evaluator: types, scopes, structs, unions, arrays, bitfields, pointers, sections, functions, builtins, format strings, dumps |
| `hexpat/src/emit.rs` | hexpat → Vest DSL |
| `hexpat/src/emit_asn1.rs` | hexpat → ASN.1 + ACN (and the Scala test harness) |
| `asn1-formats/` | ASN.1/ACN specs of `formats/`, ASN1SCC patch, verification results |
| `hexpat/src/bin/hexpat.rs` | CLI: `parse`, `run`, `format`, `emit-vest`, `emit-asn1`, `termination`, `lint`, `version` |
| `formats/` | CC0 patterns for popular formats (declarative subset) |
| `vest-formats/` | generated `.vest` + generated verified Rust + end-to-end tests |
| `interval-vest/` | `At`, backward scan and ranked-jump driver (`src/ranked.rs`), canonical Thrift compact (`src/thrift.rs`), strict ZIP and Parquet profiles (`src/zip.rs`, `src/parquet.rs`, `vest/*.vest`), fixtures |
| `scripts/` | `fetch-corpus.sh`, `regen-formats.sh`, `setup-verus.sh`, `verify-vest.sh`, `make-zip-fixtures.py`, `make-parquet-fixtures.py`, `compare-imhex.py`, `setup-asn1-tools.sh`, `regen-asn1.sh`, `verify-asn1.sh`, `fetch-z3.py`, `third-party-licenses.py` |
| `packaging/` | what goes into the binary archives next to `hexpat`: `README.txt`, Z3's licence, the pattern the workflow checks the solver with |
| `TODO.md` | open items: interpreter differences from ImHex, upstream reports, interval-vest next steps |

## Usage

```console
$ cargo build --release
$ target/release/hexpat run formats/png.hexpat image.png
png: Png @ 0x0 [5890] = Png { ... }
  signature: Signature @ 0x0 [8] = Signature { ... }
    highBit: u8 @ 0x0 [1] = 137 (0x89)
    png: char[3] @ 0x1 [3] = "PNG"
  ...
$ target/release/hexpat run --json pattern.hexpat file.bin              # JSON, identical to ImHex's export
$ target/release/hexpat format -p pattern.hexpat -i file.bin -f json -m # same, plcli-style, with metadata
$ target/release/hexpat run -I vendor/ImHex-Patterns/includes bmp.hexpat x.bmp   # with the real std library
$ target/release/hexpat emit-vest formats/elf.hexpat                    # print the Vest DSL
$ target/release/hexpat emit-asn1 formats/elf.hexpat -o out/            # ASN.1 + ACN for ASN1SCC
$ target/release/hexpat parse pattern.hexpat                            # syntax check + summary
```

`hexpat run` accepts `-I dir` for `import` resolution, `--in name=value`
for `in` variables, `--hidden`, `--max-entries N`, and `HEXPAT_TRACE=1`
prints every statement and pattern creation.

Every evaluation stops. `Limits` (`hexpat/src/interp/mod.rs`) bounds an
evaluation; a pattern that would run forever ends with an error instead.

| limit | default | `#pragma` | cap for the pragma |
|---|---|---|---|
| patterns created | 2 million | `pattern_limit` | 32 million |
| entries of one array | 1 million | `array_limit` | 32 million |
| rounds of one loop | 10 million | `loop_limit` | 100 million |
| nesting of types and function calls | 256 | `eval_depth` | 256 in the library, 4096 on the command line |
| statements executed plus patterns created | 20 million | follows the others | 320 million |

The four ImHex pragmas raise a limit, up to the cap. They never lower one,
because the defaults here are already above ImHex's (1,048,576 patterns,
65,536 entries, 4,096 rounds, depth 32). Asking for more than the cap, or
for `0`, which switches a limit off in ImHex, gives the cap: every limit
stays finite. When a pragma raises the pattern or loop limit, the step
limit follows (ten steps per pattern, two per loop round). An embedder sets
the caps in `Runtime::limit_caps`; the depth cap is the default depth
unless the caller says its stack can take more, as the command line does.

`HEXPAT_STATS=1` prints the steps and patterns of a run. The heaviest corpus
fixture uses 1.3 million steps and 0.5 million patterns, and fixtures with
many patterns run 3 to 8 steps per pattern. Reaching the default step limit
takes between a few seconds and about half a minute.

Before a limit is reached, the **measure checks** (`Limits::check_measures`,
on by default) stop a run where it goes wrong:

| check | error |
|---|---|
| an entry of a `[while(...)]` or `[]` array that does not end the array must end past where it started, inside the data | `entry 3 of the array did not advance the cursor` |
| no type is instantiated inside an instance of itself (same template arguments) at the same offset | `` `Node` is instantiated at 0x40 inside an instance of itself at the same offset `` |
| `$` is not set past the end of the data, and padding does not run past it | `` `$` set to 0x64, past the end of the data (0x4) `` |
| a loop counter that the condition reads moves in its direction in every round | `` loop counter `i` went from 255 to 0 instead of up `` |

The condition of a `[while(...)]` array may look at the data but cannot move
the array's cursor. These rules are stricter than ImHex in one known way: an
array whose entries read nothing and that ends because its condition counts
them is refused (`--no-measure-checks` turns the checks off). No corpus fixture
is affected: 159 of 177 evaluate with or without the checks.
`hexpat/tests/termination.rs` holds the cases for the limits and the checks.

### Static termination check

`hexpat termination <pattern> [-I dir]... [--all]` asks which loops and
recursions end for a reason that can be read off the pattern, without
running it (`hexpat/src/termination.rs`). It builds a graph of the types and
functions reachable from the top level and gives a verdict for every
`while`/`for` statement, every `[while(...)]` or `[]` array, and every
cycle in the graph.

**Proven**, by one of these arguments:

| argument | what is checked |
|---|---|
| counter | a variable (or `$`) moves by a constant step towards a bound, and nothing the loop does or runs can assign the bound |
| index | a counter goes up and the condition indexes an array, a string or the data (`$[i]`) with it; indexing past the end is an error |
| ranking (needs Z3) | some integer value goes down in every round and never below zero: a value shifted or divided towards zero, a step that differs between branches, a bound on an expression of the counter |
| cursor progress | every entry or round reads at least one byte on every path, and nothing it runs moves the cursor back |
| progress in a cycle | among types that contain each other, every cycle has a member that is read after at least one byte of its parent |
| no cycle | types that only reach other types need nothing; this is the rank argument of `interval-vest` |

**Run-time check**: there is no static argument, but a measure check
decides the question for each input. This covers arrays whose entries may
be empty or step back, and cycles of types through a placement or a pointer
or without a byte between two instances.

**Not proven**: only the limits end it. These are loops that none of the
arguments fits, recursive functions, and cycles that never put an
instance at the cursor (`sizeof` of the type itself, inheritance or alias
cycles, a template argument computed anew at every level).

What a loop can change is tracked by name: the variables and member paths
it assigns, and those assigned by every function and type it runs,
including through `ref` parameters. So a loop that fills `seen[i]` does
not disturb a bound read from `header.count`, and one that calls a
function which assigns `n` does disturb `i < n`.

The ranking argument (`hexpat/src/ranking.rs`, `hexpat/src/smt.rs`) runs
one round of the loop symbolically and asks the Z3 solver whether a
candidate value is non-negative at the start of every round and smaller at
its end. Storing in a typed variable is modelled as the cut it is, so a
counter that can wrap around has no ranking. Only variables with a
declared integer type are followed. Z3 is optional. The first of these
that starts is used: the binary `$HEXPAT_Z3` names (and no other, if the
variable is set; `off` means none), a copy embedded in the `hexpat` binary
(see [Binaries](#binaries)), a `z3` next to the `hexpat` binary, one on
the `PATH`, and the one `scripts/setup-verus.sh` installs. `hexpat
version` shows which. Without a solver the other arguments still run, and
the summary says that none could be started.

The exit code is 0 if everything is proven, 3 if the rest is decided by
run-time checks, and 2 if something is not proven or a name was not resolved.

```console
$ target/release/hexpat termination formats/png.hexpat --all
png.hexpat:46: array `chunks` in Png: proven: each entry reads at least 12 byte(s)
5 type(s) and 0 function(s) reachable; 1 obligation(s): 1 proven, 0 need a run-time check, 0 not proven
$ scripts/termination-sweep.py     # the 243 patterns of ImHex-Patterns
243 patterns: 201 fully proven, 26 decided by run-time checks, 16 with something not proven, 0 not analysed
611 obligations (513 distinct sites): 546 proven, 49 need a run-time check, 16 not proven
```

Without Z3 the sweep gives 198 fully proven and 23 unproven obligations.
The ten patterns in `formats/` are all fully proven. In the corpus,
57 of the 243 have nothing to prove (no loop, no unsized array, no cycle).
The 16 unproven obligations are one recursive function, two cycles with a
computed template argument, and 13 loops:

| loops | why they are not proven |
|---|---|
| `std::string::replace` (4 patterns use it) | it ends because a length is recomputed from an index at the end of each round, and because of a test before the loop; that needs a loop invariant |
| `q3demo` (3) | a bit position is advanced inside a helper that returns it packed into its result |
| `ne` (2), `pe` (1) | a `u8` counter against a wider bound; the loops of `ne` do not end on some inputs |
| `pickle` (1) | a scan with `std::mem::read_unsigned`, which returns 0 past the end of the data: no newline, no end |
| `zip` (1) | a search that is repeated from a later position until a candidate is valid |
| `dod-save` (1) | the value that goes down is declared `auto` |

The static arguments hold for evaluation with the measure checks on: the
checks keep the cursor inside the data, which bounds progress, and catch a
counter that wraps. Two things are outside the measures and left to the
depth limit: template arguments that take ever new values, and placements
into sections created along the way. `hexpat/tests/termination_analysis.rs`
holds the cases.

`scripts/termination-fuzz.py` compares the verdicts with what happens: it
evaluates each corpus pattern on mutated copies of its fixture and reports
runs that end at a limit or not at all, with the pattern's verdict. Over
14,400 runs (80 per pattern, 180 patterns) no pattern that is proven or
decided at run time reaches a limit. Along the way it found a loop in the
`ne` pattern that never ends once its `u8` counter wraps; the counter
check now stops it at the wrap.

### Lint

`hexpat lint <pattern> [data] [-I dir]... [--all]` runs the checks that
would have caught the pattern bugs found while building this repository
(`hexpat/src/lint.rs`). Warnings are things that go wrong on some input;
notes are things to look at. The exit code is 2 if there is a warning.

| check | what it reports | example from ImHex-Patterns |
|---|---|---|
| `duplicate-member` | a name declared twice on one path through a type body (through `if`, `match`, `try`/`catch`, a parent), or inside a loop | `gvas`: `propertyType` in arms of two `match`es; `msgpack`: `Type type` and later `s8 type` |
| `narrow-counter` | a loop counter of a small type that its condition does not keep in range, or an unsigned counter tested with `>= 0` | `ne`: `for (u8 i = 0, $+i < ..., i = i + 1)` |
| `narrow-offset`, `narrowing` | an offset, a literal or a wider field stored in an 8- or 16-bit variable | `pe`: `u8 cursor = $`; `bcss`: `const u8 max_path_size = 1000` |
| `missing-case` | an `if`/`else if` chain or a `match` over enum constants with no branch for some of them and no fallback; a warning if the type then reads nothing | `pe`: `FunctionTableEntry` handles 4 of 28 architectures |
| `termination` | what the static termination check does not prove (warning) or leaves to the run-time checks (note) | |
| `unused`, `unresolved` | declarations the pattern never uses; names that do not resolve | |

With a data file, the pattern is also evaluated on it:

| check | what it reports |
|---|---|
| `coverage` | how many bytes are described, and the ranges that are not |
| `overlap` | bytes described by more than one pattern, grouped by the pattern that lies over the others |
| `enum-value` | an enum field whose value is not one of its entries |
| `evaluation` | the error, if the pattern fails on the file |

```console
$ target/release/hexpat lint ne.hexpat -I includes
ne.hexpat:30: warning[narrow-counter]: loop counter `i` is u8 and wraps at 255, but the condition does not keep it below that; the loop then never ends
$ target/release/hexpat lint psafe3.hexpat test.psafe3 -I includes
test.psafe3: note[coverage]: 200 of 600 bytes are described (33.3%); not described: 0x98-0x227 (400 bytes)
test.psafe3: note[overlap]: 32 byte(s) are described more than once: `eof.HMAC` shares 32 byte(s) with 2 other patterns (first `marker` at 0x228-0x237)
$ scripts/lint-sweep.py            # the 243 patterns of ImHex-Patterns
243 patterns: 213 without warnings, 30 with warnings, 0 not analysed
```

`duplicate-member` compares the conditions two declarations are under:
the tests of `if`s and of `match` arms. On its own it knows that `c` and
`!c`, and ranges such as `v < 600` and `v >= 600`, exclude each other.
With Z3 it asks whether the conditions can hold together, which also
settles two `match`es on related values: of the five findings in
`gvas.hexpat`, the two false ones go away and the three real ones stay.
A condition that uses a variable the body assigns in between is not
compared. Where it cannot tell, the check says "may". By default only
the pattern's own file is reported (`--all` adds the files it imports);
text pulled in with `#include` counts as the pattern's own. The ten
patterns in `formats/` have no warnings. `hexpat/tests/lint.rs` holds the
cases.

### JSON export

`hexpat run --json` and `hexpat format -f json` write the pattern tree in
the same JSON that the reference implementation's `plcli format -f json`
(ImHex's `FormatterJson`) produces: a nested object keyed by variable name,
arrays as lists, `char[]` arrays and enums and characters as strings,
integers/floats/booleans as literals unless a `[[format]]` function is
attached (then its result as a string), sealed structs as their formatted
value, pointers as an object holding `*(name)`, and padding or `[[hidden]]`
patterns omitted. `-m` adds the reference's metadata fields (`__type`,
`__address`, `__size`, `__color`, `__endian`, `__comment`) to every
object. `hexpat/tests/json.rs` checks the output against the reference
project's own expected export byte for byte. Automatic colors follow the
reference palette in creation order, which can differ from ImHex when
patterns are created in a different order. The earlier structured dump
(offsets and sizes on every node) is still available as `--tree-json`.

Checked against ImHex 1.38.1 (the release flatpak's `imhex --pl format -f
json`): for `gvas.hexpat` on its nine test saves, the two exports agree
member for member. ImHex 1.38.1 percent-encodes string values (`%22…%22`);
the current pattern language writes JSON escapes, as this export does.
Strings are kept as one character per byte read, so a byte above 0x7F in
a `char` array is the character U+0080–U+00FF here, where the reference
keeps the raw byte.

Without an include directory the interpreter provides native
implementations of `std::mem`, `std::core`, `std::string`, `std::math`,
`std::time`, `std::hash::crc32`, `std::print/format/assert/error/warning`
and `type::Magic`; with `-I <ImHex-Patterns>/includes` it loads and
executes the real `.pat` standard library, where only the `builtin::std::*`
functions are native.

### Binaries

`.github/workflows/hexpat-release.yml` (at the repository root) builds
`hexpat` with Z3 4.16.0 embedded, so that `lint` and `termination` have
their solver without anything else being installed:

| Archive | Built on | Runs on |
|---|---|---|
| `hexpat-<version>-linux-x86_64.tar.gz` | `ubuntu-24.04`, linked for glibc 2.28 with `cargo zigbuild` | glibc 2.28 and later |
| `hexpat-<version>-linux-aarch64.tar.gz` | `ubuntu-24.04-arm`, the same | glibc 2.28 and later; the embedded Z3 needs 2.38 |
| `hexpat-<version>-macos-arm64.tar.gz` | `macos-15` | macOS 15 and later for the embedded Z3 |
| `hexpat-<version>-macos-x86_64.tar.gz` | `macos-15-intel` | the same |
| `hexpat-<version>-windows-x86_64.zip` | `windows-2025`, C runtime linked in | Windows 10 and later |

Every push that touches `hexpat` runs the tests on all five and keeps the
archives as workflow artifacts (named after the commit). Pushing a tag
`hexpat-v<version>`, with the version of `hexpat/Cargo.toml`, also
publishes them as a GitHub release with the `SHA256SUMS` file (also an
artifact of every run). Each archive
holds the one binary, `packaging/README.txt`, this repository's `LICENSE`,
Z3's licence and the licences of the Rust crates in the binary
(`scripts/third-party-licenses.py`).

How the solver gets in: `scripts/fetch-z3.py <platform> <dir>` downloads
the `z3-solver` wheel for the platform from PyPI, checks it against the
SHA-256 recorded in the script and extracts the solver (on Windows also
the three C++ runtime libraries `z3.exe` imports). The wheels are used
because their Linux x86-64 build runs on glibc 2.27; the archives on Z3's
release page need 2.39. Building with `HEXPAT_EMBED_Z3=<dir>` makes
`hexpat/build.rs` compile the files of that directory into the binary:

```sh
scripts/fetch-z3.py linux-x86_64 /tmp/z3
HEXPAT_EMBED_Z3=/tmp/z3 cargo build --release -p hexpat
```

The first time a solver is needed, the files are written to
`z3-<hash of the files>` in `$HEXPAT_CACHE_DIR`, or else in `hexpat` under
the user's cache directory (`$XDG_CACHE_HOME` or `~/.cache`,
`~/Library/Caches`, `%LOCALAPPDATA%`), with access for the user only, and
Z3 runs from there. On every later start each file is compared with the
embedded bytes before it is used, so a cut-off or altered copy is replaced
and not run. Without a usable cache directory, or if the embedded Z3 does
not start (an older glibc or macOS), the lookup goes on to the next place
and in the end `hexpat` works without a solver. The macOS binaries are not
signed with a developer certificate; `packaging/README.txt` says how to
get past the quarantine mark of a browser download.

## The interpreter

The evaluator follows the reference implementation's semantics: placements
(`Type name @ addr`), struct bodies executed statement by statement with the
cursor `$`, `parent`/`this`, `sizeof`/`addressof`, `if`/`match`/`try`,
`while`-sized, unsized and fixed arrays, `break`/`continue` propagation out
of nested structs into arrays, unions, bitfields (least- and
most-significant-first, nested, typed, `[[no_unique_address]]`), pointers
(`T *p : u32`, `[[pointer_base]]`), templates (`struct S<T, auto N>`,
`using A<T> = …`), namespaces and import aliases, functions with `ref`,
`auto`, defaults and parameter packs, struct-scoped locals reachable as
members, heap sections for local struct variables (`std::time::TimeConverter`
tricks work), `[[transform]]` (LEB128-style integers used as sizes),
`[[format]]`, `[[name]]`, `[[comment]]`, `[[hidden]]`, `[[inline]]`,
`[[fixed_size]]`, and an automatic `fn main()`.

Every byte decode is a `vest_lib` primitive: see
[`reader.rs`](hexpat/src/reader.rs). Widths that `vest_lib` has no single
combinator for (48/96/128 bits) are composed with `Pair`.

### Corpus results

Fetch the corpus (`scripts/fetch-corpus.sh`) and run
`IMHEX_PATTERNS=vendor/ImHex-Patterns cargo test -p hexpat --test corpus -- --nocapture`.

| Stage | Result |
|---|---|
| tree-sitter parse, no preprocessing | 286 / 287 files without `ERROR` nodes |
| preprocess + lower to AST | all top-level patterns and includes |
| interpret against the bundled fixture | 159 / 177 |

The remaining fixture failures are mostly patterns that read past the end
of a fixture that the reference runtime tolerates differently, patterns
whose fixture directory holds several files for different branches,
`std::string` edge cases, and a few unimplemented corners (`.parent` on
arbitrary patterns, some section semantics).

## hexpat → Vest

The Vest DSL describes formats declaratively, so only the format-shaped
subset of a pattern can be translated:

| hexpat | Vest |
|---|---|
| `struct S { u32 a; T b; }` | `s = { a: u32, b: t, }` |
| `u8 x[n]`, `char x[4]`, `T x[count]`, `T x[a.b]` | `[u8; @n]`, `[u8; 4]`, `[t; @count]`, `[t; @a.b]` |
| `enum E : u8 { A = 1, … }` | `e = enum { A = 1u8, …, ... }` (open) |
| `if (f == C) {…} else if (f == D) {…} else {…}` | `choose(@f) { C => …, D => …, _ => … }` |
| `match (f) { (C): …; (_): …; }` | `choose(@f) { … }` |
| `if (name == "IHDR") …` on `char name[4]` | byte-string `choose` |
| `type::Magic<"GIF"> m;` | `const m: [u8; 3] = [0x47, 0x49, 0x46]` |
| `padding[n]` | `_padN: [u8; n]` |
| `bitfield B { a : 3; b : 5; }` | `b = bits { b: u5, a: u3, }` (MSB-first order) |
| trailing `T x[while(!std::mem::eof())]` | `Vec<t>` |
| `struct A : B { … }` | B's fields inlined |

Unsupported constructs (placements inside structs, pointers, `$`
arithmetic, unsized strings, unions, locals that feed sizes, functions)
are reported as notes and the affected struct is left out rather than
emitted incorrectly. Signed integers and floats are emitted as their
unsigned width with a note, because the Vest DSL does not expose them yet.

`scripts/regen-formats.sh` (needs `cargo install vest --version 0.2.1`)
regenerates `vest-formats/vest/*.vest` and `vest-formats/src/gen/*.rs`. The
generated Rust builds with plain cargo. `scripts/setup-verus.sh` installs the
Verus release that matches the pinned vstd, and `scripts/verify-vest.sh`
checks the proofs:

```console
$ scripts/verify-vest.sh
vest-formats: verification results:: 895 verified, 0 errors (exit 0)
interval-vest: verification results:: 338 verified, 0 errors (exit 0)
```

## hexpat → ASN.1/ACN

`hexpat emit-asn1` covers the same declarative subset as `emit-vest` and
adds a few things the Vest DSL lacks: per-field byte order, conditional
members (`present-when` expressions on OPTIONAL components, so `else`
branches and `match` defaults translate), and arbitrary bit widths. ACN's
own rules change the shape of the output: length fields become
ACN-inserted fields recomputed by the encoder, conditions may only test
plain fields of the same SEQUENCE (so referenced children are inlined),
every size needs an upper bound, and enums stay open INTEGERs. The details,
the ASN1SCC fixes and the results are in [`asn1-formats/README.md`](asn1-formats/README.md).

## Tests

```console
$ cargo test                       # grammar, preprocessor, lowering, interpreter, emitter, end-to-end formats
$ cd tree-sitter-hexpat && tree-sitter test
```

`hexpat/tests/asn1.rs` checks the committed ASN.1/ACN specs against the
emitter and, once `scripts/regen-asn1.sh` has built the ASN1SCC decoders,
compares them field by field with the interpreter.

`interval-vest/tests/zip_profile.rs` runs the verified strict ZIP parser on
real archives (Python `zipfile`, Info-ZIP) and on archives that each break
one property: a gap, an overlap, a name mismatch, a fake end record in the
comment, and so on. It also checks the stage at which each one is rejected.
`interval-vest/tests/parquet_profile.rs` does the same for Parquet files from
pyarrow, DuckDB, fastparquet and Polars, plus single-property mutations
(including three non-canonical encodings of the same FileMetaData), and
checks the canonical Thrift rules on hand-written encodings.

`vest-formats/tests/formats.rs` builds a synthetic file for each format,
parses it with the verified parser, evaluates the same bytes with the
interpreter, compares the fields, and serializes the parsed value back to
the original bytes.

## Licensing

Everything here is CC0-1.0. The ImHex-Patterns corpus (GPL-2.0) is used only
as an external test input and is fetched on demand, never vendored. The
patterns in `formats/` were written for this repository. The binary
archives of the release workflow also contain an unmodified Z3 (MIT,
`packaging/Z3-LICENSE.txt`) and the Rust crates `hexpat` is built from,
with their licences in `THIRD-PARTY-LICENSES.txt`.
