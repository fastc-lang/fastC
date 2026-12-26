`str::find` delegates single-byte searches to `byte_search` and checks
both endpoints before comparing the interior of longer needles.
