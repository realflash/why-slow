# EPIC 001: Linux GUI

## US-001 As a non-technical Linux user, I want a GUI app that opens automatically when my system is resource constrained so I can see what is consuming my compute resources and take action.

### Acceptance criteria
- The app launches automatically when CPU, memory, or disk usage crosses a configurable threshold indicating the system is resource constrained.
- The app uses GTK as its GUI framework, which is available on virtually all Linux desktop distributions.
- The app window opens focused and front-most so the user can see it even when struggling to use the system.
- The app displays a clear, plain-language summary of which processes are using the most CPU, memory, and disk.
- The app includes a simple button to end or pause the top resource-consuming process, with a confirmation dialog.
- The app does not itself consume significant CPU or memory while running.

## US-002 As a non-technical user, I want to see resource usage as three side-by-side pie charts titled "Processor", "Memory", and "Storage" so I can quickly tell what is consuming my resources without scrolling through long lists.

### Acceptance criteria
- Three pie charts are displayed side-by-side, titled "Processor", "Memory", and "Storage".
- Each pie chart shows resource consumption broken down by process category.
- Processes fall into three categories: User, Background, and System.
- User processes are processes the user started from a menu, recognisable as running because they have a GUI window.
- Background processes are installed processes that may have a systray icon but no open window, or that the user may not know has a background component.
- System processes are installed with the OS and not optional from the user's point of view.
- In each pie chart, all System processes are grouped together as one segment.
- In each pie chart, all Background processes are grouped together as one segment.
- User processes are shown individually, each as its own segment.
- Apps with multiple windows are treated as one app and thus one segment, provided they were launched from the same menu entry / profile.
- Apps launched separately (for example, different Chrome profiles opened with their own `--profile-directory` argument) count as separate User segments, even if they share the same underlying binary, because each is independently started by the user and has its own window(s).
- CPU usage is reflected in the "Processor" pie chart, memory usage in the "Memory" pie chart, and disk/storage usage in the "Storage" pie chart.
- Each chart title has a very short description underneath: "Processor" means how hard the computer's brain is working; "Memory" means how much working space apps are using right now; "Storage" means how much disk space is being used.
- If processor usage is high enough that the user is likely experiencing slowness, the "Processor" pie chart is highlighted in red and the message "Processors are very busy. Can you close some of these apps?" appears underneath it.
- If RAM usage is high enough that the user is likely experiencing slowness, the "Memory" pie chart is highlighted in red and the message "Working memory is fully used. Can you close some of these apps?" appears underneath it.
- If storage activity is high enough that the user is likely experiencing slowness, the "Storage" pie chart is highlighted in red and the message "Data storage is very busy. Can you close some of these apps?" appears underneath it.
- Data storage space (free/total disk capacity) is not monitored; only storage activity is shown.
- Storage activity must not be highlighted as busy if the activity is caused by memory swapping.
- The pie charts use plain-language labels so a non-technical user can tell what is normal and what is not without scrolling.

## US-003 As a non-technical user, I want the app to show resource usage in simple terms without technical jargon so I can understand what is happening without prior knowledge.

### Acceptance criteria
- CPU, memory, and disk usage are shown as percentages with plain-language labels (for example, "Memory: 92% full").
- Process names are shown with recognizable application names rather than obscure system identifiers where possible.
- Resource-heavy processes are highlighted visually (for example, red color or warning icon).
- A short, plain-language explanation appears for the top resource user, describing what it likely is and whether it is safe to stop.
- All text uses short sentences and common words appropriate for a non-technical audience.

## US-004 As a user whose system is slow and unresponsive, I want the app to be lightweight and quick to open so it does not make the resource problem worse.

### Acceptance criteria
- The app window appears within a few seconds of being triggered.
- The app uses minimal CPU and memory while open (under a defined threshold, e.g. under 50 MB RAM and under 2% CPU when idle).
- The app does not require network access or external dependencies beyond GTK and standard Linux libraries.
- The app remains responsive even when the system is under heavy load.

## US-005 As a user, I want to be able to open the app manually from my desktop menu or panel so I can check resources anytime.

### Acceptance criteria
- The app installs a desktop entry file so it appears in the system applications menu.
- The app has a recognizable icon and name (for example, "Why Slow").
- Clicking the menu entry launches the GTK window immediately.
- The app can also be launched from a terminal with a simple command.

## US-006 As a user, I want to configure the thresholds that trigger the automatic launch so the app matches my system and preferences.

### Acceptance criteria
- A settings screen lets the user adjust CPU, memory, and disk usage thresholds for automatic launch.
- Default thresholds are sensible for typical desktop systems.
- Settings are saved to a local config file and persist between sessions.
- The settings screen is part of the same GTK window and uses simple controls (sliders or number inputs).

## US-007 As a maintainer, I want to store and update process category allocations so the app can correctly categorize processes, group multiple binaries as one app, handle renamed binaries, support other OSes, and store extra properties such as normal RAM usage.

### Acceptance criteria
- Process allocations are stored in a local config/data file mapping binary paths to a category (User, Background, or System), for example /usr/bin/docker-proxy as "Background".
- A single app can be associated with multiple binary names and is grouped together as one app for display.
- Binary names can be updated over time without losing the app's category or other stored properties.
- Each allocation record includes an OS field so the same binary can be categorized differently on different operating systems, supporting future porting.
- Additional properties can be stored per app, such as a normal/expected RAM usage amount.
- The app loads these allocations at startup and can reload them at runtime so updates take effect without restarting.
- When a running binary is not found in the allocations file, the app categorises it according to the existing category definitions: User (has a GUI window started from a menu), Background (installed process, possibly with a systray icon but no open window), or System (installed with the OS, not optional from the user's point of view).

## US-008 As a maintainer, I want the repo structured so the DB and shared logic are usable by Linux, Windows, and Mac versions, with the same code compiling to separate OS binaries, no large runtime environments (such as Java, Perl, or Python), and a small binary suitable for already-slow computers.

### Acceptance criteria
- The repo separates OS-agnostic core logic (DB schema, process categorization rules, pie-chart data model) from OS-specific code.
- The DB file format is portable and readable/writable on Linux, Windows, and Mac.
- Shared logic code lives in a common location and is compiled into each OS target binary.
- The codebase compiles to standalone native binaries for Linux, Windows, and Mac with no external runtime dependency required on the target machine.
- No Java, Perl, Python, or equivalent large runtime environment is required to build or run the app.
- The compiled binary is small (minimal dependencies) so it can be placed on and run from a computer that is already resource constrained.
- Build configuration produces distinct binaries per target OS from the same source tree.

## US-009 As a user, I want to move an app to a different category by right-clicking its pie chart segment and choosing "Move to category > [category]" so I can correct how the app classifies a process.

### Acceptance criteria
- Right-clicking a pie chart segment opens a context menu with a "Move to category" submenu.
- The submenu lists the available categories: User, Background, and System.
- Selecting a category creates or updates an override entry in the definitions DB for that app/binary.
- The override takes effect immediately, re-drawing the pie charts with the app in its new category.
- The override persists across app restarts and is used the next time the program loads.
- Overrides are stored per OS so they remain correct when the same app runs on different operating systems.
- Apps launched separately (e.g. Chrome work and personal profiles) can each be moved to a different category independently, with each override stored against that app's specific launch identity.