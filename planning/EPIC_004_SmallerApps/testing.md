# EPIC 004: Smaller apps — Testing notes

## Unit tests (in `src/platform/linux/ui.rs`)

- `stacked_labels_left_right_classification`: verifies segments are classified into left/right sides by wedge mid-angle.
- `stacked_labels_do_not_overlap`: verifies stacked labels on the same side have vertical separation >= font_px.
- `leader_line_endpoints`: verifies leader line starts at label edge nearest pie and ends at wedge midpoint on circumference.
- `draw_pie_chart_in_drilldown_populates_label_boxes`: verifies `label_boxes` is populated for the drill-down chart after drawing.

## Integration tests (in `tests/integration.rs`)

- None required beyond existing segment hit-test tests.

## UI tests (in `tests/ui/test_epic4_ui.py`)

- `test_drilldown_labels_stacked_left_right`: opens drill-down, verifies labels appear stacked on left/right sides (via screenshot or AT-SPI label positions).
- `test_drilldown_label_click_opens_app_properties`: clicks a stacked label and verifies the Application properties window opens for that app.
- `test_drilldown_system_background_labels_not_clickable`: verifies System/Background labels (if present) do not open properties when clicked.

## Harness updates

- `ui_harness.py`: no changes expected; existing AppProcess / drilldown flow suffices.
