import type {
  FeatureState,
  Health,
  Problem,
  ProblemCode,
  Readiness,
  ServerStatus,
  UnavailableReason,
  operations,
} from '@bullion/contracts';

// `tsc` does the real checking: it fails if a line below an expected error is accepted.

type Ready = operations['ready'];

const problem: Problem = {
  type: 'https://bullion.invalid/problems/not-found',
  title: 'Not found',
  status: 404,
  code: 'NOT_FOUND',
  request_id: 'req_1',
};

function describeReason(reason: UnavailableReason): string {
  switch (reason) {
    case 'STARTING':
      return 'Starting';
    default:
      return `Unavailable (${reason})`;
  }
}

test('known and future values of an open enum can be handled', () => {
  const future: UnavailableReason = 'ADDED_LATER';
  const code: ProblemCode = 'ADDED_LATER';
  expect(describeReason('STARTING')).toBe('Starting');
  expect(describeReason(future)).toBe('Unavailable (ADDED_LATER)');
  expect({ ...problem, code }.code).toBe('ADDED_LATER');
  // @ts-expect-error -- still a string
  const wrong: UnavailableReason = 5;
  expect(wrong).toBe(5);
});

test('closed enums, missing fields and null are refused', () => {
  // @ts-expect-error -- not a status of the server
  const status: ServerStatus = 'PAUSED';
  // @ts-expect-error -- lower case in the API
  const health: Health = { status: 'OK' };
  // @ts-expect-error -- absent, never null
  const feature: FeatureState = { name: 'TRADING', status: 'AVAILABLE', reason: null };
  // @ts-expect-error -- `features` is missing
  const readiness: Readiness = { status: 'READY', checks: [] };
  expect([status, health, feature, readiness]).toHaveLength(4);
});

test('both answers of /ready have the same body and a request ID', () => {
  const body: Readiness = {
    status: 'NOT_READY',
    checks: [{ name: 'PROVIDER_CONFIGURATION', status: 'OK' }],
    features: [{ name: 'TRADING', status: 'UNAVAILABLE', reason: 'DEPENDENCY_UNAVAILABLE' }],
  };
  const ready: Ready['responses'][200]['content']['application/json'] = body;
  const notReady: Ready['responses'][503]['content']['application/json'] = body;
  const id: Ready['responses'][503]['headers']['X-Request-Id'] = 'req_1';
  // @ts-expect-error -- an answer of the application always has one
  const noId: Ready['responses'][200]['headers']['X-Request-Id'] = undefined;
  // @ts-expect-error -- an answer of the HTTP layer has no body
  const bare: NonNullable<Ready['responses'][431]['content']> = {};
  expect([ready, notReady, id, noId, bare]).toHaveLength(5);
});
