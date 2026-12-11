// Requests to the engineer server's /api endpoints, with the link's token.

export function apiGet(token: string, path: string): Promise<Response> {
  return fetch(`${path}?t=${encodeURIComponent(token)}`, { cache: "no-store" });
}

/** The JSON body of a successful request; throws with the server's message otherwise. */
export async function apiJson<T>(token: string, path: string): Promise<T> {
  const res = await apiGet(token, path);
  if (!res.ok) throw new Error((await res.text()) || `HTTP ${res.status}`);
  return (await res.json()) as T;
}
