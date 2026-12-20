; ackyDevelop's own Go rules, for GoLand-like colours. They go after the
; grammar's, and where several match one name the last one wins, so the
; more particular rules come last.

; Reading a field stays plain text: `s.listenAddr`.
(selector_expression
  field: (field_identifier) @variable.member)

; Fields declared in a struct: `Name string`.
(field_declaration
  name: (field_identifier) @attribute)

; Keys in a composite literal: `Addr: s.listenAddr`.
(keyed_element
  key: (literal_element (identifier) @attribute))

; Method calls are functions: `s.serverMu.Lock()`, `l.SetDefault(…)`.
(call_expression
  function: (selector_expression
    field: (field_identifier) @function))

; A method's own name: `func (s *Shop) list(…)`.
(method_declaration
  name: (field_identifier) @function)
