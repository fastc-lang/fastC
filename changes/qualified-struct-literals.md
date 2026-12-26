Struct literals accept module paths such as `geometry::Point { x: 3 }`.
Their field checks follow the selected module even when another module
declares a struct with the same name.
