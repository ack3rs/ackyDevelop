(pair [(bare_key) (quoted_key) (dotted_key)] @property)
(table ["[" "]" (bare_key) (quoted_key) (dotted_key)] @constant)
(table_array_element ["[[" "]]" (bare_key) (quoted_key) (dotted_key)] @constant)
(string) @string
[(integer) (float)] @number
[(boolean) (offset_date_time) (local_date_time) (local_date) (local_time)] @constant
(comment) @comment
["=" ","] @punctuation
