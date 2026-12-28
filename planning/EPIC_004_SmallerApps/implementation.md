# EPIC 004: Smaller apps — Implementation notes

## Approach

In drill-down mode, segment labels are no longer placed at the wedge edge around the pie. Instead they are stacked vertically on the left and right sides of the drawing area, left-justified on the left and right-justified on the right. A thin leader line connects each label to the midpoint of its segment's wedge on the pie circumference. Labels are clickable and open the Application properties window for the corresponding app.

## Files changed

- `src/platform/linux/ui.rs`
  - `AppState`: new `label_boxes` field (`HashMap<String, Vec<(Rectangle, Option<String>)>>`) storing per-chart label bounding boxes and their launch identities for hit testing.
  - `draw_pie_chart`: gains `in_drilldown` parameter (already present from prior work). In drill-down mode, computes stacked label positions and leader lines; in three-pie view, keeps existing wedge-edge label behaviour.
  - `draw_placeholder`: unchanged.
  - Draw closure: passes `in_drilldown` to `draw_pie_chart` (already present); after drawing in drill-down mode, populates `label_boxes` for that chart.
  - Click handler: in drill-down mode, first hit-tests against `label_boxes`; on a match opens Application properties for that identity. Falls back to segment hit testing.
  - `Rectangle` from `gdk4` used for label hit-test boxes.

## Label layout algorithm (drill-down only)

1. For each labelled segment, compute its wedge mid-angle and the label's text extents.
2. Classify the segment as left side (`mid_angle` points left, `cos < 0`) or right side (`cos >= 0`).
3. On each side, sort labels by their wedge's vertical centre (`ly`) and stack top-to-bottom with `font_px` line spacing, clamped so labels do not overlap.
4. Left side labels are left-justified starting at a small margin from the left edge; right side labels are right-justified ending at a small margin from the right edge.
5. Draw a leader line from the label edge nearest the pie to the wedge midpoint on the pie circumference.

## Hit testing

- `label_boxes` is keyed by chart title and stores `(Rectangle, Option<launch_identity>)` pairs.
- On click in drill-down mode: iterate `label_boxes` for the clicked chart; if the click falls in a rect with a `Some(identity)`, open Application properties for that identity.
- Otherwise fall through to existing `segment_at_position` segment hit testing.

## Tests

- Unit test for stacked label layout (left/right classification, no overlap).
- Unit test for leader line endpoints.
- UI test (in `tests/ui/test_epic4_ui.py`) verifying labels are stacked and clickable in drill-down mode.
