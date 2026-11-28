use rmcp::schemars::{Schema, SchemaGenerator, json_schema};

pub fn nullable_string(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "anyOf": [
            { "type": "string" },
            { "type": "null" }
        ]
    })
}

pub fn object(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": "object"
    })
}
