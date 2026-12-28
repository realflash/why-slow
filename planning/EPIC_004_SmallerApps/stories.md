# EPIC 004: Smaller apps

This epic improves the drill-down pie chart view so that small segments — which are hard to target with the mouse — are easy to read, click, and edit.

## US-001: Labels stacked on left and right

As a user, in drill-down mode I want the segment labels stacked on the left and right sides of the pie instead of hovering over the segment edges, so that small segments remain readable even when their wedges are too thin for an on-wedge label.

### Acceptance criteria

- In drill-down mode, segment labels are stacked vertically on the left side (left-justified) and right side (right-justified) of the drawing area.
- Each label is vertically aligned roughly with its segment's wedge position; segments stacked on the same side do not overlap.
- In the three-pie view, labels continue to sit on their wedge edges as before.
- Long segment names are not truncated in drill-down mode.

## US-002: Lines between labels and segments

As a user, in drill-down mode I want a thin leader line drawn from each stacked label to its segment's wedge so it is clear which segment each label refers to.

### Acceptance criteria

- In drill-down mode, a thin line connects each label to the midpoint of its segment's wedge on the pie circumference.
- The line starts at the label edge nearest the pie and ends at the segment's wedge midpoint.
- Leader lines use a neutral grey colour and do not obscure the pie segments.
- In the three-pie view, no leader lines are drawn.

## US-003: Labels clickable as are the segments

As a user, in drill-down mode I want to click a stacked segment label to open the Application properties window for that app, just as clicking the segment itself does.

### Acceptance criteria

- In drill-down mode, clicking a stacked segment label opens the Application properties window for the corresponding app (same behaviour as clicking the segment).
- Labels for non-user segments (System, Background) are not clickable.
- Clicking outside any label or segment in drill-down does nothing (the Return control closes drill-down).
- In the three-pie view, clicking a segment continues to open Application properties; there are no stacked labels to click there.
