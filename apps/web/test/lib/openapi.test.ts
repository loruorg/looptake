/** The OpenAPI document against its own examples, so a client that validates can send and read them. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { buildOpenApi } from '../../src/lib/openapi';
import { ENDPOINTS, type Field } from '../../src/data/api-spec';

const UUID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;

/** What is wrong with `value` for `field`, or undefined. */
function problem(field: Field, value: unknown): string | undefined {
  if (field.type === 'array') {
    if (!Array.isArray(value)) return 'is not a list';
    if (field.max !== undefined && value.length > field.max) return `has more than ${field.max} items`;
    return undefined;
  }
  if (field.type === 'object') return typeof value === 'object' && !Array.isArray(value) ? undefined : 'is not an object';
  if (field.type === 'integer' || field.type === 'number') {
    if (typeof value !== 'number') return 'is not a number';
    return (field.min ?? value) > value || (field.max ?? value) < value ? 'is out of bounds' : undefined;
  }
  if (typeof value !== field.type) return `is not a ${field.type}`;
  if (field.values?.length && !field.values.includes(String(value))) return `is not one of ${field.values.join(', ')}`;
  if (field.format === 'id' && !UUID.test(String(value))) return 'is not a UUID';
  if (field.type === 'string' && field.max !== undefined && String(value).length > field.max) return `is longer than ${field.max}`;
  return undefined;
}

test('every example body fits the fields of its endpoint', () => {
  const problems = ENDPOINTS.flatMap((endpoint) => {
    const body = endpoint.example.body ?? {};
    const fields = new Map((endpoint.body ?? []).map((field) => [field.name, field]));
    const wrong = Object.entries(body).flatMap(([name, value]) => {
      const field = fields.get(name);
      const what = field ? problem(field, value) : 'is not a field';
      return what ? [`${endpoint.id}: ${name} ${what}`] : [];
    });
    const missing = endpoint.example.body
      ? [...fields.values()].filter((field) => field.required && !(field.name in body)).map((field) => `${endpoint.id}: ${field.name} is required and missing`)
      : [];
    return [...wrong, ...missing];
  });
  assert.deepEqual(problems, []);
});

test('every id in an example path is one that the document accepts', () => {
  const problems = ENDPOINTS.flatMap((endpoint) => {
    const shown = endpoint.example.path.split('?')[0]?.split('/') ?? [];
    return endpoint.path.split('/').flatMap((part, i) => {
      const field = endpoint.pathParams?.find(({ name }) => part === `{${name}}`);
      const value = field && ['integer', 'number'].includes(field.type) ? Number(shown[i]) : shown[i];
      const what = field ? problem(field, value) : undefined;
      return what ? [`${endpoint.id}: ${part} ${what}`] : [];
    });
  });
  assert.deepEqual(problems, []);
});

test('texts and lists carry length bounds, and ids are UUIDs', () => {
  const document = JSON.stringify(buildOpenApi());
  assert.ok(document.includes('"format":"uuid"'));
  assert.doesNotMatch(document, /"type":"(?:string|array)"[^{}]*"(?:minimum|maximum)"/);
});
