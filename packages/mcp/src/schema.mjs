/**
 * Registry fields to JSON Schema, and a local validator for the same schema.
 *
 * Every tool's `inputSchema` is built from the registry. The validator runs because most clients
 * do not; it returns `invalid_input`, as the API would, naming the field.
 */

/** JSON Schema `format` values that are standard and understood. The registry's `id` and
 * `timezone` hints are not: they would be annotations no validator acts on, and both are already
 * described in the field's own description. */
const STANDARD_FORMATS = new Set(['uri', 'date-time', 'date']);

/**
 * One registry field as a JSON Schema property.
 *
 * @param {object} field
 * @returns {object}
 */
export function fieldToSchema(field) {
  /** @type {Record<string, unknown>} */
  // `json` is any JSON value, so the schema names no type.
  const schema = field.type === 'json' ? {} : { type: field.type };

  if (field.description) schema.description = field.description;

  if (field.type === 'array') {
    const items = { type: field.items ?? 'string' };
    // A closed set on an array field constrains the items, not the array: `events` accepts a
    // list of event names, and each one has to be in the set.
    if (field.values?.length) items.enum = [...field.values];
    schema.items = items;
  } else if (field.values?.length) {
    schema.enum = [...field.values];
  }

  if (field.format && STANDARD_FORMATS.has(field.format)) schema.format = field.format;
  if (field.min !== undefined) schema.minimum = field.min;
  if (field.max !== undefined) schema.maximum = field.max;
  if (field.default !== undefined) schema.default = field.default;

  return schema;
}

/**
 * An object schema over a list of registry fields plus any extra properties this package adds.
 *
 * @param {readonly object[]} fields registry fields
 * @param {Record<string, object>} [extra] hand-built properties (`confirm`, `idempotencyKey`)
 * @param {string[]} [alsoRequired] names of extra properties that are required
 */
export function buildInputSchema(fields, extra = {}, alsoRequired = []) {
  /** @type {Record<string, object>} */
  const properties = {};
  /** @type {string[]} */
  const required = [];

  for (const field of fields) {
    // First definition wins. The studio dispatcher merges fourteen bodies and the shared fields
    // (`script`, `duration`, `language`) are declared identically in each.
    if (properties[field.name]) continue;
    properties[field.name] = fieldToSchema(field);
    if (field.required) required.push(field.name);
  }

  for (const [name, schema] of Object.entries(extra)) properties[name] = schema;
  for (const name of alsoRequired) if (!required.includes(name)) required.push(name);

  const schema = {
    type: 'object',
    properties,
    // Closed on purpose: an unknown property is nearly always a typo or a field from a different
    // tool, and forwarding it to the API would either be ignored silently or 400 with a message
    // about a field the agent believes it sent correctly.
    additionalProperties: false,
  };
  if (required.length) schema.required = required;
  return schema;
}

/** `integer 1-10`, `enum`, `string[]` — the same shape the reference prints. */
function describeType(schema) {
  if (schema.enum) return `one of ${schema.enum.join(', ')}`;
  if (schema.type === 'array') return `${schema.items?.type ?? 'string'}[]`;
  if (schema.minimum !== undefined && schema.maximum !== undefined) {
    return `${schema.type} ${schema.minimum}-${schema.maximum}`;
  }
  if (schema.minimum !== undefined) return `${schema.type} >= ${schema.minimum}`;
  if (schema.maximum !== undefined) return `${schema.type} <= ${schema.maximum}`;
  return String(schema.type);
}

/** The JSON type of a value, as JSON Schema names it. */
function jsonTypeOf(value) {
  if (value === null) return 'null';
  if (Array.isArray(value)) return 'array';
  if (Number.isInteger(value)) return 'integer';
  return typeof value;
}

/**
 * Checks one value against one property schema, appending problems. Nothing is coerced: `"3"` for
 * an integer is reported.
 */
function checkValue(name, schema, value, problems) {
  const actual = jsonTypeOf(value);

  if (schema.type === 'integer') {
    if (!Number.isInteger(value)) {
      problems.push(`\`${name}\` must be an integer, received ${actual}`);
      return;
    }
  } else if (schema.type === 'number') {
    if (typeof value !== 'number' || Number.isNaN(value)) {
      problems.push(`\`${name}\` must be a number, received ${actual}`);
      return;
    }
  } else if (schema.type === 'array') {
    if (!Array.isArray(value)) {
      problems.push(`\`${name}\` must be an array, received ${actual}`);
      return;
    }
  } else if (schema.type === 'object') {
    if (actual !== 'object') {
      problems.push(`\`${name}\` must be an object, received ${actual}`);
      return;
    }
  } else if (schema.type === 'boolean') {
    if (typeof value !== 'boolean') {
      problems.push(`\`${name}\` must be a boolean, received ${actual}`);
      return;
    }
  } else if (schema.type === 'string' && typeof value !== 'string') {
    problems.push(`\`${name}\` must be a string, received ${actual}`);
    return;
  }

  if (schema.enum && !schema.enum.includes(value)) {
    problems.push(`\`${name}\` must be ${describeType(schema)}`);
  }
  if (schema.minimum !== undefined && value < schema.minimum) {
    problems.push(`\`${name}\` must be ${describeType(schema)}`);
  }
  if (schema.maximum !== undefined && value > schema.maximum) {
    problems.push(`\`${name}\` must be ${describeType(schema)}`);
  }

  if (schema.type === 'array') {
    const itemSchema = schema.items ?? { type: 'string' };
    value.forEach((item, index) => checkValue(`${name}[${index}]`, itemSchema, item, problems));
  }

  // A URL without a scheme is the single most common bad argument, and the API's own 400 for it
  // arrives one round trip and one rate-limit slot later than this one.
  if (schema.format === 'uri' && typeof value === 'string') {
    let parsed = null;
    try {
      parsed = new URL(value);
    } catch {
      problems.push(`\`${name}\` must be an absolute URL, for example https://example.com/a.mp4`);
    }
    if (parsed && parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
      problems.push(`\`${name}\` must be an http or https URL`);
    }
  }

  if ((schema.format === 'date-time' || schema.format === 'date') && typeof value === 'string') {
    if (Number.isNaN(Date.parse(value))) {
      problems.push(
        schema.format === 'date'
          ? `\`${name}\` must be an ISO date, for example 2026-09-01`
          : `\`${name}\` must be an ISO 8601 timestamp, for example 2026-09-01T15:00:00Z`,
      );
    }
  }
}

/**
 * Validates arguments against a schema built by `buildInputSchema`.
 *
 * @returns {string[]} the problems, empty when the arguments are usable
 */
export function validateArguments(schema, args) {
  /** @type {string[]} */
  const problems = [];
  const values = args ?? {};

  if (jsonTypeOf(values) !== 'object') return ['arguments must be a JSON object'];

  for (const name of schema.required ?? []) {
    if (values[name] === undefined || values[name] === null) {
      problems.push(`\`${name}\` is required`);
    }
  }

  for (const [name, value] of Object.entries(values)) {
    if (value === undefined) continue;
    const property = schema.properties[name];
    if (!property) {
      const known = Object.keys(schema.properties).join(', ');
      problems.push(`\`${name}\` is not a parameter of this tool. Accepted: ${known}`);
      continue;
    }
    if (value === null) continue; // an explicit null is "not set", not a type error
    checkValue(name, property, value, problems);
  }

  return problems;
}
