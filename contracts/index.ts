// The types of the REST API. There is nothing here at run time: use `import type`.
//
// An enum that can grow accepts any string, so code that handles it needs a default branch.
export type {
  CheckName,
  CheckStatus,
  FeatureName,
  FeatureState,
  FeatureStatus,
  Health,
  HealthStatus,
  Problem,
  ProblemCode,
  Readiness,
  ReadinessCheck,
  RequestId,
  ServerStatus,
  UnavailableReason,
  operations,
  paths,
} from './generated/openapi';
