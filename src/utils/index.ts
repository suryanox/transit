export const getStatusColor = (status: number): string => {
  if (status >= 500 || status === 0) return "#ef5b5b";
  if (status >= 400) return "#e5a13a";
  if (status >= 300) return "#8aa4c8";
  return "#4cc38a";
};

export const SLOW_COLOR = "#e5a13a";

export const methodStyle = (method: string): { color: string; fontWeight: number } => {
  if (method === "DELETE") return { color: "#ef5b5b", fontWeight: 700 };
  if (["GET", "HEAD", "OPTIONS"].includes(method)) return { color: "#8b8f98", fontWeight: 500 };
  return { color: "#e6e6ea", fontWeight: 700 };
};

const STATUS_TEXT: Record<number, string> = {
  200: "OK",
  201: "Created",
  202: "Accepted",
  204: "No Content",
  206: "Partial Content",
  301: "Moved Permanently",
  302: "Found",
  303: "See Other",
  304: "Not Modified",
  307: "Temporary Redirect",
  308: "Permanent Redirect",
  400: "Bad Request",
  401: "Unauthorized",
  403: "Forbidden",
  404: "Not Found",
  405: "Method Not Allowed",
  408: "Request Timeout",
  409: "Conflict",
  410: "Gone",
  422: "Unprocessable Entity",
  429: "Too Many Requests",
  500: "Internal Server Error",
  501: "Not Implemented",
  502: "Bad Gateway",
  503: "Service Unavailable",
  504: "Gateway Timeout",
};

export const statusText = (status: number): string =>
  status === 0 ? "No response" : (STATUS_TEXT[status] ?? "");

export const formatDuration = (ms: number): string =>
  ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;

export const formatJson = (str: string | null): string | null => {
  if (!str) return null;
  try {
    return JSON.stringify(JSON.parse(str), null, 2);
  } catch {
    return str;
  }
};

export type HeaderValues = Record<string, string | string[]>;

export const headerPairs = (headers: HeaderValues): [string, string][] =>
  Object.entries(headers)
    .sort(([a], [b]) => a.localeCompare(b))
    .flatMap(([name, value]) => [value].flat().map((item): [string, string] => [name, item]));
