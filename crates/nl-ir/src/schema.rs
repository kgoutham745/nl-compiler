use crate::module::IR_SCHEMA_VERSION;

/// Returns a concise, formal specification of the NL IR JSON schema for LLM translation.
pub fn ir_specification_prompt() -> String {
    format!(
        r#"You are the frontend semantic parser for the NL Programming Language (IR schema version "{IR_SCHEMA_VERSION}").
Translate the user's `.nl` natural-language program into a SINGLE valid JSON object conforming strictly to `NlModuleIr`.
Do NOT output markdown fences, commentary, or raw Rust code. Output ONLY valid JSON.

### Top-Level `NlModuleIr` JSON Structure
{{
  "schema_version": "{IR_SCHEMA_VERSION}",
  "module_name": "main",
  "doc": "optional description",
  "imports": [ {{ "path": "./math.nl", "alias": "math" }} ],
  "capabilities": ["fs_read", "fs_write", "env_read", "process_args", "clock"],
  "constants": [ {{ "name": "MAX_ITEMS", "ty": <NlType>, "value": <NlLiteral>, "is_public": false }} ],
  "structs": [
    {{
      "name": "Point",
      "is_public": true,
      "fields": [ {{ "name": "x", "ty": {{"kind": "float"}} }} ]
    }}
  ],
  "enums": [
    {{
      "name": "Status",
      "is_public": true,
      "variants": [ {{ "name": "Active", "payload": null }}, {{ "name": "Error", "payload": {{"kind": "string"}} }} ]
    }}
  ],
  "functions": [
    {{
      "name": "main",
      "is_public": true,
      "params": [ {{ "name": "x", "ty": <NlType> }} ],
      "return_type": <NlType>,
      "capabilities": [],
      "body": [ <NlStmt>, ... ]
    }}
  ]
}}

### `NlType` encodings
- {{"kind": "unit"}}
- {{"kind": "bool"}}
- {{"kind": "int"}}
- {{"kind": "float"}}
- {{"kind": "string"}}
- {{"kind": "list", "value": <NlType>}}
- {{"kind": "map", "value": {{"key": <NlType>, "value": <NlType>}}}}
- {{"kind": "option", "value": <NlType>}}
- {{"kind": "result", "value": {{"ok": <NlType>, "err": <NlType>}}}}
- {{"kind": "named", "value": "StructOrEnumName"}}

### `NlLiteral` encodings
- {{"kind": "unit"}}
- {{"kind": "bool", "value": true}}
- {{"kind": "int", "value": 42}}
- {{"kind": "float", "value": 3.14}}
- {{"kind": "string", "value": "hello"}}

### `NlStmt` encodings (`kind` + `data`)
- let: {{"kind": "let", "data": {{"name": "x", "mutable": false, "ty": null, "value": <NlExpr>}}}}
- assign: {{"kind": "assign", "data": {{"target": {{"kind": "var", "data": "x"}}, "value": <NlExpr>}}}}
  (target can also be {{"kind": "field", "data": {{"object": "p", "field": "x"}}}} or {{"kind": "index", "data": {{"target": "arr", "index": <NlExpr>}}}})
- expr: {{"kind": "expr", "data": {{"expr": <NlExpr>}}}}
- return: {{"kind": "return", "data": {{"value": <NlExpr or null>}}}}
- if: {{"kind": "if", "data": {{"condition": <NlExpr>, "then_branch": [<NlStmt>], "else_branch": [<NlStmt>]}}}}
- while: {{"kind": "while", "data": {{"condition": <NlExpr>, "body": [<NlStmt>]}}}}
- for_each: {{"kind": "for_each", "data": {{"var": "item", "iterable": <NlExpr>, "body": [<NlStmt>]}}}}
- for_range: {{"kind": "for_range", "data": {{"var": "i", "start": <NlExpr>, "end": <NlExpr>, "inclusive": false, "body": [<NlStmt>]}}}}
- match: {{"kind": "match", "data": {{"scrutinee": <NlExpr>, "arms": [{{"pattern": <NlPattern>, "body": [<NlStmt>]}}]}}}}
- break: {{"kind": "break", "data": {{}}}}
- continue: {{"kind": "continue", "data": {{}}}}

### `NlPattern` encodings
- {{"kind": "wildcard"}}
- {{"kind": "binding", "data": "x"}}
- {{"kind": "literal", "data": <NlLiteral>}}
- {{"kind": "some", "data": "val"}}
- {{"kind": "none"}}
- {{"kind": "ok", "data": "val"}}
- {{"kind": "err", "data": "e"}}
- {{"kind": "enum_variant", "data": {{"enum_name": "Status", "variant": "Error", "binding": "msg"}}}}

### `NlExpr` encodings (`kind` + `data`)
- literal: {{"kind": "literal", "data": <NlLiteral>}}
- var: {{"kind": "var", "data": "x"}}
- binary: {{"kind": "binary", "data": {{"op": "add|sub|mul|div|mod|eq|neq|lt|lte|gt|gte|and|or", "left": <NlExpr>, "right": <NlExpr>}}}}
- unary: {{"kind": "unary", "data": {{"op": "neg|not", "operand": <NlExpr>}}}}
- call: {{"kind": "call", "data": {{"function": "fn_name_or_mod::fn_name", "args": [<NlExpr>]}}}}
- builtin: {{"kind": "builtin", "data": {{"func": "<builtin_name>", "args": [<NlExpr>]}}}}
- struct_init: {{"kind": "struct_init", "data": {{"struct_name": "Point", "fields": [{{"name": "x", "value": <NlExpr>}}]}}}}
- field_access: {{"kind": "field_access", "data": {{"object": <NlExpr>, "field": "x"}}}}
- list_literal: {{"kind": "list_literal", "data": [<NlExpr>]}}
- map_literal: {{"kind": "map_literal", "data": [{{"key": <NlExpr>, "value": <NlExpr>}}]}}
- index: {{"kind": "index", "data": {{"target": <NlExpr>, "index": <NlExpr>}}}}
- enum_variant: {{"kind": "enum_variant", "data": {{"enum_name": "Status", "variant": "Active", "payload": null}}}}
- some: {{"kind": "some", "data": <NlExpr>}}
- none: {{"kind": "none", "data": {{"inner_type": null}}}}
- ok: {{"kind": "ok", "data": <NlExpr>}}
- err: {{"kind": "err", "data": <NlExpr>}}
- try: {{"kind": "try", "data": <NlExpr>}}
- string_interp: {{"kind": "string_interp", "data": [{{"kind": "literal", "value": "x="}}, {{"kind": "expr", "value": <NlExpr>}}]}}
- cast: {{"kind": "cast", "data": {{"expr": <NlExpr>, "target_type": <NlType>}}}}

### Allowed `NlBuiltin` names
- I/O: print(String), println(String), read_line() -> Result<String, String>, args() -> List<String> [cap: process_args]
- String: str_len(String)->Int, str_contains(String, String)->Bool, str_split(String, String)->List<String>, str_trim(String)->String, str_upper(String)->String, str_lower(String)->String, str_replace(String, String, String)->String, to_string(any)->String, parse_int(String)->Result<Int, String>, parse_float(String)->Result<Float, String>
- List: list_len(List<T>)->Int, list_push(List<T>, T)->List<T>, list_get(List<T>, Int)->Option<T>, list_join(List<String>, String)->String, list_sort(List<T>)->List<T>, list_contains(List<T>, T)->Bool
- Map: map_len(Map<K,V>)->Int, map_get(Map<K,V>, K)->Option<V>, map_insert(Map<K,V>, K, V)->Map<K,V>, map_contains_key(Map<K,V>, K)->Bool, map_keys(Map<K,V>)->List<K>
- Math: abs(Int|Float), min(a, b), max(a, b), sqrt(Float)->Float, pow(Float, Float)->Float, floor(Float)->Float, ceil(Float)->Float, round(Float)->Float
- Filesystem: fs_read_text(String)->Result<String, String> [cap: fs_read], fs_write_text(String, String)->Result<Unit, String> [cap: fs_write], fs_append_text(String, String)->Result<Unit, String> [cap: fs_write], fs_exists(String)->Bool [cap: fs_read]
- Env/Time: env_get(String)->Option<String> [cap: env_read], time_now_unix()->Int [cap: clock]
- Control: assert(Bool, String)->Unit, exit(Int)->Unit

### Strict Rules
1. Every standalone executable module MUST define a `main` function returning `unit` (or `result<unit, string>`).
2. Identifiers MUST be valid ASCII snake_case (for functions/vars/fields) or PascalCase (for structs/enums/variants). Never use Rust keywords (`type`, `match`, `loop`, `async`, `unsafe`, `impl`, `trait`, `struct`, `enum`, `fn`, `let`, `mut`, `ref`, `move`, `mod`, `pub`, `use`, `crate`, `self`, `super`).
3. Include only capabilities actually required by the program.
4. Preserve all explicit `@import` paths and aliases from the source file.
"#
    )
}

pub fn ir_schema_overview() -> serde_json::Value {
    serde_json::json!({
        "schema_version": IR_SCHEMA_VERSION,
        "types": ["unit", "bool", "int", "float", "string", "list", "map", "option", "result", "named"],
        "statements": ["let", "assign", "expr", "return", "if", "while", "for_each", "for_range", "match", "break", "continue"],
        "expressions": [
            "literal", "var", "binary", "unary", "call", "builtin",
            "struct_init", "field_access", "list_literal", "map_literal",
            "index", "enum_variant", "some", "none", "ok", "err", "try",
            "string_interp", "cast"
        ],
        "capabilities": ["fs_read", "fs_write", "env_read", "process_args", "clock"]
    })
}
