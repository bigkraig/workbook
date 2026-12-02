'use client';

import {useEffect} from "react";
import {useReportWebVitals} from "next/web-vitals";
import {reportError, reportEvent, VitalName} from "@/lib/report";

const VITALS: VitalName[] = ["LCP", "INP", "CLS"];

/** Sends what goes wrong in the browser, and how fast pages felt, to the API. Renders nothing. */
export function Reporting() {
  useReportWebVitals((metric) => {
    const name = metric.name as VitalName;
    if (VITALS.includes(name)) {
      reportEvent({kind: "vital", message: name, name, value: metric.value});
    }
  });

  useEffect(() => {
    const onError = (event: ErrorEvent) => {
      // A script from another origin that failed says only "Script error." and nothing useful.
      if (!event.error && event.message === "Script error.") return;
      reportError("error", event.error ?? event.message);
    };
    const onRejection = (event: PromiseRejectionEvent) => {
      const reason = event.reason;
      if (reason instanceof Error && reason.name === "AbortError") return;
      reportError("error", reason);
    };
    window.addEventListener("error", onError);
    window.addEventListener("unhandledrejection", onRejection);
    return () => {
      window.removeEventListener("error", onError);
      window.removeEventListener("unhandledrejection", onRejection);
    };
  }, []);

  return null;
}
