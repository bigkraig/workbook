import {apiFetch} from "./http";
const Base = process.env.NEXT_PUBLIC_API_HOST + "/v1";

/** Who the signed-in person is to this Workbook. */
export interface Me {
  email: string | null;
  allowed: boolean;
  owner: boolean;
  invite_only: boolean;
  message: string | null;
}

export interface Invitation {
  email: string;
  note: string | null;
  invited_by: string | null;
  /** Unix seconds. */
  created_at: number;
  /** Unix seconds of their first visit; null until they have signed in. */
  accepted_at: number | null;
}

export interface People {
  owners: string[];
  invitations: Invitation[];
}

/** Null when the server doesn't say (an older API, or it can't be reached): nothing is held back then. */
export async function GetMe(): Promise<Me | null> {
  const response = await apiFetch(Base + "/me");
  if (!response.ok) return null;
  return await response.json();
}

async function fail(response: Response, fallback: string): Promise<never> {
  const said = (await response.text().catch(() => "")).trim();
  throw new Error(said || fallback);
}

export async function ListPeople(): Promise<People> {
  const response = await apiFetch(Base + "/invitations");
  if (!response.ok) await fail(response, "Couldn’t load the list");
  return await response.json();
}

export async function Invite(email: string, note: string): Promise<Invitation> {
  const response = await apiFetch(Base + "/invitations", {
    method: "POST",
    headers: {"Content-Type": "application/json"},
    body: JSON.stringify({email, note: note || null}),
  });
  if (!response.ok) await fail(response, "Couldn’t send the invitation");
  return await response.json();
}

export async function RemoveInvitation(email: string): Promise<void> {
  const response = await apiFetch(Base + "/invitations/" + encodeURIComponent(email), {method: "DELETE"});
  if (!response.ok && response.status != 404) await fail(response, "Couldn’t remove them");
}
