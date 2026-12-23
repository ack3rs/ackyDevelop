; YAML: keys red, plain words in the text colour, quoted text pink, numbers
; yellow. Later patterns win. Block keys and apiVersion's and kind's values
; are also found line by line (highlight/yaml.rs), as Helm's {{ … }} can stop
; the grammar making sense of the file.

[
  (double_quote_scalar)
  (single_quote_scalar)
  (block_scalar)
] @string

[
  (integer_scalar)
  (float_scalar)
] @number.yaml

(boolean_scalar) @boolean

(null_scalar) @constant.builtin

(comment) @comment

[
  (anchor_name)
  (alias_name)
] @variable.builtin

(tag) @type

[
  (yaml_directive)
  (tag_directive)
  (reserved_directive)
] @attribute

(block_mapping_pair
  key: (flow_node
    [
      (double_quote_scalar)
      (single_quote_scalar)
    ] @tag))

(block_mapping_pair
  key: (flow_node
    (plain_scalar
      (string_scalar) @tag)))

(flow_mapping
  (_
    key: (flow_node
      [
        (double_quote_scalar)
        (single_quote_scalar)
      ] @tag)))

(flow_mapping
  (_
    key: (flow_node
      (plain_scalar
        (string_scalar) @tag))))
