import { RequestLog } from "../types";

// A client follows a redirect almost immediately, so a later match is a new request.
const FOLLOW_WINDOW_MS = 5000;

function follows(previous: RequestLog, next: RequestLog): boolean {
  if (previous.redirect_to !== next.path) return false;

  // 307 and 308 keep the method. The others may switch to GET.
  const keepsMethod = previous.response_status === 307 || previous.response_status === 308;
  if (next.method !== previous.method && (keepsMethod || next.method !== "GET")) return false;

  // Timestamps are taken when a response completes.
  const startedAt = Date.parse(next.timestamp) - next.duration_ms;
  const gap = startedAt - Date.parse(previous.timestamp);
  return gap >= -100 && gap <= FOLLOW_WINDOW_MS;
}

/** Groups requests (oldest first) into threads: an original request and the redirects it led to. */
export function groupRedirects(logs: RequestLog[]): RequestLog[][] {
  const threads: RequestLog[][] = [];

  for (const log of logs) {
    const thread = [...threads].reverse().find((items) => follows(items[items.length - 1], log));
    if (thread) thread.push(log);
    else threads.push([log]);
  }

  return threads;
}
