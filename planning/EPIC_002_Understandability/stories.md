# EPIC 002: Understandability

This epic aims to take the app from raw live data to a view that a non-technical user understands as a pointer to how to improve system performance by closing apps hogging resources.

## US-001: CPU busy scenarios

As a user, I want CPU to be highlighted as an issue when any scenario likely to be interpreted by a user as the computer being slow. The GUI might show different things based on different scenarios.

### Acceptance criteria

- An application that has a binary that is consuming all available cycles of the processor(s) upon which it is scheduled over a period of time and doesn't appear to be letting up could be stuck, and should be highlighted as a potential problem. 
- When all cores are scheduled constantly and there are few available cycles, the whole processor pie should be highlighted as a problem.
- The proportion of the processor pie occupied by applications across all categories should accurately reflect the proportion of total possible CPU cycles. Empty space in the pie represents spare capacity and should never be bundled into any segment or forced to fill the pie.
- The pie chart must never appear 100% full unless total CPU usage is actually at or near 100% of system capacity.

## US-002: Memory busy scenarios

As a user, I want Memory to be highlighted as an issue when physical RAM is exhausted or near-exhausted, because that is what makes the computer feel slow.

### Acceptance criteria

- 100% of the memory pie represents total physical RAM (MemTotal from /proc/meminfo). Swap space is not counted: users experience slowness when physical memory is exhausted, whether or not swap is being used.
- The occupied proportion of the memory pie reflects physical memory that is actively in use and not readily reclaimable: MemTotal minus MemAvailable. Cached and buffer memory that the kernel can reclaim counts as spare capacity, not as used memory.
- Empty space in the memory pie represents spare physical memory and should never be bundled into any segment or forced to fill the pie.
- The pie chart must never appear 100% full unless physical memory is actually at or near 100% exhausted.
- The memory busy condition is "is swapping occurring?" — active swap-in/swap-out from /proc/vmstat — rather than a usage percentage threshold: active swapping is what makes the computer feel slow.
- Swap activity is measured as a rate (KB/s) and smoothed over the same 3–5 refresh moving average as the chart values. The alert fires when the smoothed rate reaches a configurable threshold (default 50 KB/s), chosen comfortably above the 4 KiB page granularity over a 2 s refresh (~2 KB/s per page) so a single paged-in page does not trip it.
- The swap threshold is a user setting (in KB/s) that can be changed in the Settings dialogue for experimentation.
- When the swap threshold is reached, the whole memory pie should be highlighted as a problem with a plain-language suggestion to close apps.
- High physical memory usage without significant swap activity does not, by itself, highlight the memory pie.

## US-003: Storage busy scenarios

As a user, I want Storage to be highlighted as an issue when disk activity is high enough that the computer feels sluggish because processes are waiting on I/O.

### Acceptance criteria

- 100% of the storage pie represents the system's disk activity saturation threshold. This is determined automatically from system information (bus type, bus speed, rotational vs solid-state device, and observed sustained throughput from /proc/diskstats). The disk rate is no longer a user-configurable setting in the settings dialogue.
- The occupied proportion of the storage pie reflects current disk read/write activity as a proportion of that saturation threshold. Empty space represents spare disk bandwidth and should never be bundled into any segment or forced to fill the pie.
- Per-process disk activity (from /proc/<pid>/io) is preserved for User and Background segments so the user can see which app is driving the I/O.
- Disk activity that cannot be attributed to a specific process (kernel readahead, filesystem metadata, kernel threads, etc., from /proc/diskstats) is categorised as System and shown as a separate System segment.
- /proc/<pid>/io and /proc/diskstats measure different things (page-cache references vs. physical block-device transfers), so they are not expected to reconcile exactly; the higher of the two is used as the pie total to avoid under-reporting.
- The pie chart must never appear 100% full unless disk activity is actually at or near the saturation threshold.
- Storage activity caused by memory swapping must not be highlighted as a storage problem: swapping is a symptom of exhausted physical memory, not a storage problem in itself. Where the cause can be determined, swapping-related activity should be excluded from the busy determination and the pie should point the user at the Memory chart instead.
- When disk activity is at or near the saturation threshold, the whole storage pie should be highlighted as a problem with a plain-language suggestion to close apps or wait for the operation to finish.

## US-012: Automatic disk saturation threshold

As a user, I want the app to determine the disk saturation threshold automatically so I don't have to configure it.

### Acceptance criteria

- At startup, the app reads bus type and speed from /sys (PCIe link speed/width for NVMe, SATA link class, USB speed class) to compute a theoretical bus bandwidth ceiling.
- The app detects whether each storage device is rotational (HDD) or solid-state (SSD/NVMe) from /sys/block/<device>/queue/rotational.
- The app measures actual sustained throughput over time from /proc/diskstats (sectors read/written, I/O time, in-progress requests) to establish an observed peak per device.
- The saturation threshold for each device is set as a percentage of the lower of the theoretical bus ceiling and the observed sustained peak.
- The per-device thresholds are combined into a single system-wide threshold for the storage pie.
- If no reliable system information is available, a conservative default is used.


## US-004: Refresh speed and smoothing
As a user, I want the pie charts to update smoothly so I can tell what is happening instead of seeing values flicker wildly between refreshes.

### Acceptance criteria

- The charts refresh at a fixed interval (currently every 2 seconds).
- Each chart value is a moving average over multiple refreshes (e.g. the last 3–5 samples, roughly 6–10 seconds) rather than an instantaneous delta over a single interval.
- Short bursts that last only one refresh do not cause a slice to jump to 100% and then collapse to 0% on the next refresh.
- Sustained load is still reflected within a few seconds, so the app remains responsive to real changes.
- Empty space continues to represent spare capacity: smoothing must not push the pie to appear 100% full unless sustained usage is actually at or near capacity.
- Smoothing must not cause segments to jump position or change colour between refreshes (see US-013).

## US-005: Traditional menu bar

As a user, I want a traditional menu bar so that settings and other options are in a familiar place instead of scattered buttons.

### Acceptance criteria

- The Settings button is moved into a menu bar (for example, a hamburger menu or a Gtk.MenuBar) instead of being a standalone button in the main window.
- The menu bar is clearly labelled and discoverable.
- Additional menu options (for example, Manage Allocations, About, Quit) can be added to the same menu without redesigning the main window layout.
- The main window no longer has a standalone Settings button.

## US-006: Startup state

As a user, I want to see a clear "Looking..." state while the app gathers its first round of data, instead of empty or misleading pie charts.

### Acceptance criteria

- On first launch, before the first moving-average sample has been calculated, no pie charts are shown.
- Instead, the main part of the display shows a "Looking..." message.
- There is no "Refreshed" status label at the bottom of the window.
- Once the first average has been calculated, the pies are drawn with the first set of data.
- Subsequent refreshes update the pies in place without returning to the "Looking..." state.

## US-007: Plain-language resource labels

As a user, I want each resource to be described in plain language so I understand what it means without technical jargon.

### Acceptance criteria

- Processor label: "Does the work your applications request. Apps share processors."
- Memory label: "Working memory in use. Apps share memory."
- Storage label: "How busy your storage devices are saving and loading data. Apps share storage device(s)."
- Labels appear underneath each pie chart title.
- All labels use short sentences and common words appropriate for a non-technical audience.

## US-008: Resource drilldown

As a user, I want to click on a pie chart to expand it so I can see the individual segments more clearly.

### Acceptance criteria

- Left-clicking or right-clicking on a pie chart at the top level expands that pie to occupy the whole application space.
- Right-click no longer opens a "Move to category" menu at the pie level; category changes are made through the "Manage Allocations" menu option instead.
- When expanded, the larger pie makes individual segments and their labels easier to read.
- Clicking on empty space or on the System/Background segment in drill-down does nothing (it does not return to the main view). The close/return control is used to return to the three-pie side-by-side view.
- A close/return control is always visible when in drill-down view so the user can explicitly return to the main three-pie view.
- The drilldown works for all three charts: Processor, Memory, and Storage.
- While expanded, the other two charts are hidden but continue to update in the background.

## US-009: Pause button

As a user, I want to pause data collection so I can study the current state of the pie charts without values changing.

### Acceptance criteria

- A pause button is available on both the main three-pie screen and the drill-down screen.
- Clicking pause stops data collection and freezes the pie(s) on the last average calculated.
- The pause button toggles to a resume button when paused.
- Clicking resume resumes data collection and unpauses the pie(s).
- While paused, the "Looking..." / "Refreshed" states do not change and no new samples are collected.

## US-010: Application properties

As a user, I want to view and edit the properties of an application from the drill-down view so I can correct its name, category, and constituent binaries.

### Acceptance criteria

- Left-clicking or right-clicking on a segment in drill-down view opens an Application properties window.
- The window shows:
  - An editable display name field defaulting to the current label.
  - A drop-down category selection field (User / Background / System).
  - A list of binary names that form this application.
  - A merge button.
  - A save button.
  - A cancel button.
- The user can modify the category and display name.
- The user can add, edit, and delete binaries from the list.
- All processes belong to one application. One application can have many processes.
- Saving updates the DB and immediately updates the pie chart shown.
- Cancelling abandons all changes.
- Merging presents a list of other application definitions.
- The user selects one target application and merges the originally selected application into it.
- The two lists of binaries are merged and set as the list of binaries for the second (target) selected application.
- The first (originally selected) application is archived in the DB and only exists for the future implementation of an undo feature.

## US-011: Attention-grabbing warnings

As a user, I want warnings to be impossible to miss so I immediately know which resource is causing slowness.

### Acceptance criteria

- Red is never used as a pie chart colour except for alerted segments where an application is considered a problem (for example, an application using all of a processor). Non-alerted segments keep their stable normal colours (see US-013).
- An alerted segment shows specific warning text such as "Application x is using all of a processor. Possibly stuck."
- When a warning is displayed, the whole pie segment area of the screen has its background colour changed to pink.
- Warning text is displayed in bold.
- The warning presentation looks like a tile encompassing the resource title, explanation, pie chart, and warning text.
- Warnings appear for all three resources: Processor, Memory, and Storage.

## US-013: Stable segment order and colours

As a user, I want each application's segment to stay in the same place and keep the same colour between refreshes so I can track what is happening without re-learning the chart every 2 seconds.

### Acceptance criteria

- System and Background segments keep fixed positions (System first, then Background) and fixed colours (System blue-ish, Background green-ish) in every chart.
- The System and Background segments are ordered and coloured independently of any usage value.
- User application segments are sized using the resource that chart represents (Processor: CPU, Memory: memory, Storage: disk); a chart's segment sizes are not ordered by the usage of a different resource.
- A user application's position (order) in the pie does not change from one refresh to the next just because its usage went up or down: once an application has a place in the order it keeps that place for the rest of the session.
- New applications appearing for the first time are added to the order without moving existing applications.
- An application whose usage momentarily drops to zero (or is briefly not running) keeps its place and colour, so it does not shift other segments when it returns.
- Each user application has a stable colour that does not change between refreshes; the same application uses the same colour in all three charts.
- Adjacent segments are not given the same colour, so neighbouring slices remain distinguishable.
- No application is assigned the System or Background colour, and the number of applications is not limited by the palette size (colours are extended rather than wrapped onto existing/neighbouring ones).
- The only colour change for a segment is the US-011 alert handling: the alerted segment turns red (and back to its normal colour when no longer alerted).
- The stable order and colour apply in both the three-pie view and drill-down view.
