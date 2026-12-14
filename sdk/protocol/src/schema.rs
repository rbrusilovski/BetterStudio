//! The JSON Schema settings every BetterStudio schema is generated with (decision 0005 rule 9).
//!
//! They live here, beside the types, so the schema registry in `betterstudio_sdk::schemas` and
//! the operation registry in `betterstudio-core` (decision 0006 rule 9) produce the same schemas
//! from the same settings, and 1.5 can hand an operation's schemas to MCP unchanged.

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;

/// The schema of what `T` accepts when deserialized: draft 2020-12, the settings rmcp 3.13.0
/// uses for MCP tool input schemas (decision 0005 rule 9).
pub fn input_schema<T: JsonSchema>() -> schemars::Schema {
    SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>()
}

/// The schema of what `T` writes when serialized: draft 2020-12 with `for_serialize`, the
/// settings rmcp 3.13.0 uses for MCP tool output schemas (decision 0005 rule 9). A field with a
/// default that is always written is `required` here, though readers may treat it as optional.
pub fn output_schema<T: JsonSchema>() -> schemars::Schema {
    SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
}
