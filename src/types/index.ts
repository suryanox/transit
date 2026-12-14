export interface ProxyEndpoint {
  id: string;
  local_port: number;
  destination_url: string;
  created_at: string;
  error?: string | null;
}

export interface RequestLog {
  id: string;
  endpoint_id: string;
  timestamp: string;
  method: string;
  path: string;
  request_headers: Record<string, string | string[]>;
  request_body: string | null;
  request_body_base64?: boolean;
  query_params: Record<string, string>;
  response_status: number;
  response_headers: Record<string, string | string[]>;
  response_body: string | null;
  duration_ms: number;
  redirect_to: string | null;
  in_progress: boolean;
  response_truncated: boolean;
  mocked?: boolean;
  simulated?: string | null;
}

export type FailureKind = "latency" | "error" | "drop";

export interface FailureRule {
  id: string;
  enabled: boolean;
  method: string;
  path: string;
  kind: FailureKind;
  latency_ms: number;
  status: number;
  probability: number;
}

export interface MockRule {
  id: string;
  enabled: boolean;
  method: string;
  path: string;
  status: number;
  headers: [string, string][];
  body: string;
  delay_ms: number;
}
