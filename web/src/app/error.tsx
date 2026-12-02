'use client';

import React, {useEffect} from "react";
import clsx from "clsx";
import {reportError} from "@/lib/report";

/** Shown in place of a page that threw while rendering. */
export default function PageError({error, reset}: { error: Error & { digest?: string }; reset: () => void }) {
  useEffect(() => {
    reportError("crash", error);
  }, [error]);

  return (
    <main className={clsx("flex min-h-[60vh] items-center justify-center p-6")}>
      <div className={clsx("max-w-md text-center")}>
        <h1 className={clsx("text-2xl font-medium")}>This page didn’t load</h1>
        <p className={clsx("mt-3 text-[15px] leading-relaxed text-ink/70")}>
          Something went wrong showing it. The problem has been reported.
        </p>
        <button onClick={reset}
                className={clsx("mt-6 rounded-sm bg-ink px-4 py-2 text-[14px] font-medium text-white transition-colors hover:bg-brass hover:text-ink")}>
          Try again
        </button>
      </div>
    </main>
  );
}
