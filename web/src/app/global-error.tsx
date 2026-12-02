'use client';

import React, {useEffect} from "react";
import {reportError} from "@/lib/report";

/** Shown when the whole app (the layout included) threw. No stylesheet is loaded here, so the styles are inline. */
export default function GlobalError({error, reset}: { error: Error & { digest?: string }; reset: () => void }) {
  useEffect(() => {
    reportError("crash", error);
  }, [error]);

  return (
    <html lang="en">
    <body style={{margin: 0, fontFamily: "system-ui, sans-serif", background: "#16181D", color: "#fff"}}>
    <main style={{minHeight: "100vh", display: "flex", alignItems: "center", justifyContent: "center", padding: 24}}>
      <div style={{maxWidth: 420, textAlign: "center"}}>
        <h1 style={{fontSize: 24, fontWeight: 500}}>Workbook didn’t load</h1>
        <p style={{marginTop: 12, fontSize: 15, lineHeight: 1.6, opacity: 0.7}}>
          Something went wrong. The problem has been reported.
        </p>
        <button onClick={reset}
                style={{marginTop: 24, padding: "8px 16px", fontSize: 14, border: 0, borderRadius: 2, cursor: "pointer"}}>
          Try again
        </button>
      </div>
    </main>
    </body>
    </html>
  );
}
