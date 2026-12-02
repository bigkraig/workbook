'use client';

import React from "react";
import clsx from "clsx";
import useSWR from "swr";
import {GetMe} from "@/lib/api";
import {WorkbookMark} from "@/app/ui/WorkbookMark";

/** Who the signed-in person is; shared by everything that asks. */
export function useMe() {
  return useSWR("me", GetMe, {revalidateOnFocus: false, shouldRetryOnError: false});
}

/** Shows the app to people who are let in, and tells the others why they aren't. */
export function AccessGate({children}: { children: React.ReactNode }) {
  const {data: me} = useMe();
  if (me && !me.allowed) {
    return (
      <main className={clsx("flex min-h-screen items-center justify-center bg-ink p-6")}>
        <div className={clsx("max-w-md text-center text-white")}>
          <div className={clsx("flex justify-center")}><WorkbookMark className={clsx("h-11 w-11")}/></div>
          <p className={clsx("mt-3 font-mono text-lg uppercase tracking-[0.32em]")}>Workbook</p>
          <h1 className={clsx("mt-8 text-2xl font-medium")}>You’re not on the list yet</h1>
          <p className={clsx("mt-3 text-[15px] leading-relaxed text-white/70")}>
            This Workbook is invite-only. Ask its owner to invite the address you signed in with:
          </p>
          {me.email && (
            <p className={clsx("mt-4 select-all break-all rounded-sm bg-white/10 px-3 py-2 font-mono text-[14px] text-brass")}>{me.email}</p>
          )}
          <p className={clsx("mt-4 text-sm leading-relaxed text-white/45")}>
            If you chose Hide My Email when signing in with Apple, this private address is the one to pass on.
          </p>
          <button onClick={() => window.location.reload()}
                  className={clsx("mt-8 rounded-sm bg-brass px-4 py-2 text-[14px] font-medium text-ink transition-colors hover:bg-white")}>
            Try again
          </button>
        </div>
      </main>
    );
  }
  return <>{children}</>;
}
