# TODO

- "Test my disk speed" feature — a user-initiated benchmark that writes and reads a temporary file (100–500 MB, bypassing page cache where possible) to measure real-world read/write MB/s and calibrate the saturation threshold per device. Runs in a background thread so the UI does not freeze.
