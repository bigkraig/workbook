'use client';

import React, {useState} from "react";
import Link from "next/link";
import clsx from "clsx";
import useSWR from "swr";
import {Invitation, Invite, ListPeople, RemoveInvitation} from "@/lib/api";
import {useMe} from "@/components/Access/AccessGate";

function day(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString(undefined, {year: "numeric", month: "short", day: "numeric"});
}

/** Who may use this Workbook: the owners, and the people they have invited. */
export default function PeoplePage() {
  const {data: me} = useMe();
  const {data: people, error, mutate} = useSWR(me?.owner ? "people" : null, ListPeople);
  const [email, setEmail] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  async function invite(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    try {
      await Invite(email, note);
      setEmail("");
      setNote("");
      await mutate();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : "Couldn’t send the invitation");
    } finally {
      setBusy(false);
    }
  }

  async function remove(invitation: Invitation) {
    const question = invitation.accepted_at
      ? `Take away ${invitation.email}’s access? They are signed out of the manuals at once.`
      : `Withdraw the invitation for ${invitation.email}?`;
    if (!window.confirm(question)) return;
    setProblem(null);
    try {
      await RemoveInvitation(invitation.email);
      await mutate();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : "Couldn’t remove them");
    }
  }

  const field = "min-w-0 rounded-sm border border-line bg-white px-3 py-2 text-[15px] text-ink placeholder:text-muted focus:border-brass focus:outline-none";

  return (
    <div className={clsx("min-h-screen bg-paper")}>
      <header className={clsx("flex items-center gap-3 border-b border-line bg-white px-4 py-3")}>
        <Link href="/" className={clsx("rounded-sm bg-ink px-3 py-1.5 text-[13px] text-white transition-colors hover:bg-brass hover:text-ink")}>← Garage</Link>
        <h1 className={clsx("text-[17px] font-medium text-ink")}>People</h1>
        {me?.email && <span className={clsx("ml-auto truncate font-mono text-[12px] text-muted")}>{me.email}</span>}
      </header>
      <main className={clsx("mx-auto flex max-w-2xl flex-col gap-4 p-4")}>
        {me && !me.invite_only && (
          <p className={clsx("border border-line bg-white p-4 text-[15px] text-muted")}>
            Access to this Workbook isn’t managed here: the server has no owners configured, so it serves whoever its sign-in gate lets through.
          </p>
        )}
        {me && me.invite_only && !me.owner && (
          <p className={clsx("border border-line bg-white p-4 text-[15px] text-muted")}>
            Only an owner of this Workbook can manage who has access.
          </p>
        )}
        {me?.owner && (
          <>
            <form onSubmit={invite} className={clsx("border border-line bg-white p-4")}>
              <h2 className={clsx("text-[15px] font-medium text-ink")}>Invite someone</h2>
              <p className={clsx("mt-1 text-sm leading-relaxed text-muted")}>
                They get in the next time they sign in with Apple using this address. Have them choose Share My Email;
                with Hide My Email, Apple gives a private address instead and that one has to be invited.
              </p>
              <div className={clsx("mt-3 flex flex-col gap-2 sm:flex-row")}>
                <input type="email" required value={email} onChange={e => setEmail(e.target.value)}
                       placeholder="name@example.com" aria-label="Email address" autoComplete="off"
                       className={clsx(field, "sm:flex-[2]")}/>
                <input type="text" value={note} onChange={e => setNote(e.target.value)}
                       placeholder="Who is this? (optional)" aria-label="Note"
                       className={clsx(field, "sm:flex-[2]")}/>
                <button type="submit" disabled={busy}
                        className={clsx("rounded-sm bg-ink px-4 py-2 text-[14px] font-medium text-white transition-colors hover:bg-brass hover:text-ink disabled:opacity-50")}>
                  Invite
                </button>
              </div>
              {problem && <p role="alert" className={clsx("mt-2 text-sm text-porschered")}>{problem}</p>}
            </form>

            <section className={clsx("border border-line bg-white")}>
              <h2 className={clsx("border-b border-line px-4 py-3 text-[15px] font-medium text-ink")}>Who has access</h2>
              {error && <p role="alert" className={clsx("px-4 py-3 text-sm text-porschered")}>{error.message}</p>}
              <ul className={clsx("divide-y divide-line")}>
                {people?.owners.map(owner => (
                  <li key={owner} className={clsx("flex items-center gap-3 px-4 py-3")}>
                    <div className={clsx("min-w-0 flex-1")}>
                      <p className={clsx("break-all text-[15px] text-ink")}>{owner}</p>
                      <p className={clsx("text-[12px] text-muted")}>Always has access{owner == me.email ? " · you" : ""}</p>
                    </div>
                    <span className={clsx("rounded-sm bg-ink px-2 py-0.5 font-mono text-[11px] uppercase tracking-wide text-white")}>Owner</span>
                  </li>
                ))}
                {people?.invitations.map(invitation => (
                  <li key={invitation.email} className={clsx("flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3")}>
                    <div className={clsx("min-w-0 flex-1")}>
                      <p className={clsx("break-all text-[15px] text-ink")}>
                        {invitation.email}
                        {invitation.note && <span className={clsx("ml-2 text-sm text-muted")}>{invitation.note}</span>}
                      </p>
                      <p className={clsx("text-[12px] text-muted")}>
                        Invited {day(invitation.created_at)}
                        {invitation.accepted_at ? ` · first signed in ${day(invitation.accepted_at)}` : " · hasn’t signed in yet"}
                      </p>
                    </div>
                    <span className={clsx("rounded-sm px-2 py-0.5 font-mono text-[11px] uppercase tracking-wide",
                                          invitation.accepted_at ? "bg-brass-wash text-brass-dim" : "bg-paper text-muted")}>
                      {invitation.accepted_at ? "Joined" : "Invited"}
                    </span>
                    <button onClick={() => remove(invitation)}
                            className={clsx("rounded-sm border border-line px-3 py-1.5 text-[13px] text-ink transition-colors hover:border-porschered hover:text-porschered")}>
                      {invitation.accepted_at ? "Remove" : "Withdraw"}
                    </button>
                  </li>
                ))}
              </ul>
              {people && people.invitations.length == 0 && (
                <p className={clsx("border-t border-line px-4 py-3 text-sm text-muted")}>Nobody else has been invited yet.</p>
              )}
            </section>
          </>
        )}
      </main>
    </div>
  );
}
