import {reportEvent, scrubRoute} from "@/lib/report";

/**
 * `fetch` for the API. Behaves exactly like `fetch`; a call the server failed (5xx) or that never got an answer is
 * also reported, with the API's request id when there is one. A cancelled call isn't a failure.
 */
export async function apiFetch(input: string, init?: RequestInit): Promise<Response> {
  const method = (init?.method ?? "GET").toUpperCase();
  const route = () => {
    try {
      return scrubRoute(new URL(input, window.location.href).pathname);
    } catch {
      return "";
    }
  };
  let response: Response;
  try {
    response = await fetch(input, init);
  } catch (err) {
    const name = err instanceof Error ? err.name : "";
    if (name !== "AbortError" && typeof window !== "undefined") {
      reportEvent({kind: "api_error", message: `${method} ${route()} got no answer`});
    }
    throw err;
  }
  if (response.status >= 500 && typeof window !== "undefined") {
    reportEvent({
      kind: "api_error",
      message: `${method} ${route()} → ${response.status}`,
      requestId: response.headers.get("x-request-id") ?? undefined,
    });
  }
  return response;
}
