`compile --reproducible` and `build --reproducible` resolve modules and
specifications from the real entry path. C source maps use basenames.
Standalone module edits invalidate the single-file compile shortcut.
