# why-slow

A lightweight GUI app that helps non-technical Linux users understand where their local compute resources are going when the system is resource constrained and everything feels slow.

## What it does

`why-slow` launches automatically when CPU, memory, or disk activity crosses a configurable threshold, and shows three side-by-side pie charts — **Processor**, **Memory**, and **Storage** — breaking resource usage down into three plain-language categories:

- **User** — apps you started yourself, each with its own window
- **Background** — installed processes that may run without an open window
- **System** — OS-installed processes that aren't optional from your point of view

Each chart has a short plain-language description underneath (e.g. "Processor means how hard the computer's brain is working"). If a resource is likely causing slowness, its chart turns red with a simple suggestion like "Processors are very busy. Can you close some of these apps?".

You can right-click any pie-chart segment to move that app to a different category, and your choice is saved so it applies next time the app opens.

## Design goals

- Runs on **GTK**, available on virtually all Linux desktop distributions.
- Compiles to a small standalone native binary — **no Java, Python, Perl, or equivalent runtime** required on the target machine.
- Lightweight enough to run usefully on a computer that is already slow.
- Structured so the core logic and database are portable to future Windows and Mac versions, with OS-specific code isolated.

## Supported operating systems

### Linux
- Minimum kernel: **5.4 LTS** (covers Ubuntu 20.04+, Debian 10+, RHEL 8+, and similar).
- Pressure-stall information auto-launch requires kernel **4.20+**; older kernels fall back to periodic polling.
- GTK4 userspace (glibc 2.28+).

### Windows (future)
- Minimum: **Windows 10 version 21H2** (Windows 11 also supported).

### macOS (future)
- Minimum: **macOS 10.15 Catalina** (Intel) / **macOS 11.0 Big Sur** (Apple Silicon).

Linux is the primary target. Windows and Mac builds reuse the same core logic with platform-specific UI layers, distributed as separate native binaries from the same source tree.

## Installation

Linux releases are distributed as a single standalone binary plus a `.desktop` file for your applications menu. No runtime environment needs to be installed first.

See [planning/EPIC_001_Linux_GUI/stories.md](planning/EPIC_001_Linux_GUI/stories.md) for the full user stories and acceptance criteria, [implementation.md](planning/EPIC_001_Linux_GUI/implementation.md) for the technical design, and [testing.md](planning/EPIC_001_Linux_GUI/testing.md) for the testing and release strategy.

## License

This project is licensed under the GNU General Public License v3.0. See [LICENSE](LICENSE) for the full text.
