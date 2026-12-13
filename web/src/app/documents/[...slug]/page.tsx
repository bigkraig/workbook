'use client';

import {usePathname} from "next/navigation";
import React, {useEffect, useState} from "react";
import {ArrowBack, PictureAsPdf} from "@mui/icons-material";
import {SideBarIndex} from "@/components/SideBarIndex";
import clsx from "clsx";
import {GetMediaImageUrl, GetTranslations, GetWorkshopLiterature, IWorkshopLiterature} from "@/lib/api";
import {WorkshopLiterature} from "@/components/WorkshopLiterature";
import {DocumentContext} from "@/lib";

function back() {
  window.history.go(-1);
  return false;
}

export default function Home() {
  let parts = usePathname().split("?")[0].split("/");
  let hkap_id = parts[4];

  let [workshopLiterature, setWorkshopLiterature] = useState<IWorkshopLiterature>()
  let [translations, setTranslations] = useState<Map<string, string>>()

  const [failed, setFailed] = useState(false);

  const [isToolsTableVisible, setToolsTableVisible] = useState(false);

  function toggleToolsTableVisible() {
    setToolsTableVisible(v => (!v));
  }

  const [isTechValuesTableVisible, setTechValuesTableVisible] = useState(false);

  function toggleTechValuesTableVisible() {
    setTechValuesTableVisible(v => (!v));
  }

  const [isPartsTableVisible, setPartsTableVisible] = useState(false);

  function togglePartsTableVisible() {
    setPartsTableVisible(v => (!v));
  }

  useEffect(() => {
    if (!hkap_id) {
      return
    }
    setFailed(false);

    GetWorkshopLiterature(hkap_id)
      .then(content => setWorkshopLiterature(content))
      .catch(err => {
        console.error('Failed to load workshop literature:', err);
        setFailed(true);
      });
    GetTranslations()
      .then(content => setTranslations(content))
      .catch(err => {
        console.error('Failed to load translations:', err);
      });
  }, [hkap_id])

  const docTitle = workshopLiterature?.title;
  useEffect(() => {
    if (docTitle) {
      document.title = `${docTitle} · Workbook`;
    }
    // Leaving the document gives the tab its plain name back.
    return () => { document.title = "Workbook"; };
  }, [docTitle])

  if (failed) {
    return <p role="alert">This document couldn't be loaded.</p>
  }

  if (!workshopLiterature || !translations) {
    return (
      <div role="status" aria-label="Loading document" className={clsx("min-h-screen bg-paper")}>
        <div className={clsx("flex items-center gap-3 border-b border-line bg-white px-3 py-2.5")}>
          <div className={clsx("size-9 shrink-0 rounded-sm bg-ink/90")}/>
          <div className={clsx("h-4 w-56 max-w-[60vw] animate-pulse rounded bg-line")}/>
        </div>
        <div className={clsx("mx-auto max-w-3xl space-y-3 p-6")}>
          <div className={clsx("h-6 w-1/2 animate-pulse rounded bg-line")}/>
          <div className={clsx("h-4 w-full animate-pulse rounded bg-line")}/>
          <div className={clsx("h-4 w-11/12 animate-pulse rounded bg-line")}/>
          <div className={clsx("h-4 w-4/5 animate-pulse rounded bg-line")}/>
        </div>
      </div>
    )
  }

  const dtype = (workshopLiterature.documentType || "").toUpperCase();
  const badgeCls = "bg-brass-wash text-brass-dim";
  // Only show the TOC sidebar when there's actually a TOC — otherwise it's a blank
  // white column and the paper background should just run to the edge.
  const hasToc = Array.isArray(workshopLiterature.toc) && workshopLiterature.toc.length > 0;

  return (
    <DocumentContext.Provider
      value={{
        isToolsTableVisible,
        toggleToolsTableVisible,
        isTechValuesTableVisible,
        toggleTechValuesTableVisible,
        isPartsTableVisible,
        togglePartsTableVisible
      }}>
      <div className={clsx("min-h-screen bg-paper")}>
        <header className={clsx("sticky top-0 z-20 flex items-center gap-3 border-b border-line bg-white px-3 py-2.5 print:hidden")}>
          <button onClick={back} aria-label="Back"
                  className={clsx("inline-flex size-9 shrink-0 items-center justify-center rounded-sm bg-ink text-white",
                                  "transition-colors hover:bg-brass hover:text-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brass")}>
            <ArrowBack fontSize="small"/>
          </button>
          <span className={clsx("inline-flex items-center justify-center min-w-[2.6rem] px-1.5 py-1 rounded-sm font-mono text-[11px] leading-none tracking-wide", badgeCls)}>
            {dtype || "—"}
          </span>
          {workshopLiterature.kdnr && (
            <span className={clsx("shrink-0 font-mono text-[13px] text-brass-dim")}>{workshopLiterature.kdnr}</span>
          )}
          <h1 className={clsx("truncate text-[15px] font-medium text-ink")}>{workshopLiterature.title}</h1>
          {/* A document converted from a PDF keeps the PDF as its original; the bar is always in reach. */}
          {String(workshopLiterature.fileFormat).toLowerCase() == "xml" && workshopLiterature.mediaCloudFileId && (
            <a href={GetMediaImageUrl(workshopLiterature.mediaCloudFileId)} target="_blank" rel="noreferrer"
               title="Open the original PDF"
               className={clsx("ml-auto inline-flex shrink-0 items-center gap-1.5 rounded-sm border border-line px-2.5 py-1.5",
                               "text-[13px] font-medium text-ink transition-colors hover:border-brass hover:text-brass-dim")}>
              <PictureAsPdf fontSize="small"/>
              <span className={clsx("hidden sm:inline")}>Original PDF</span>
            </a>
          )}
        </header>

        <div className={clsx("grid grid-cols-6")}>
          <main className={clsx(hasToc ? "col-span-6 lg:col-span-5" : "col-span-6", "p-0 lg:p-2 print:overflow-visible")}>
            <WorkshopLiterature hkap_id={hkap_id} translations={translations}/>
          </main>
          {hasToc && (
            <aside id="sideBar" className={clsx("hidden lg:block lg:col-span-1 border-l border-line bg-white print:hidden")}>
              <div className={clsx("sticky top-14")}>
                <SideBarIndex toc={workshopLiterature.toc}></SideBarIndex>
              </div>
            </aside>
          )}
        </div>
      </div>
    </DocumentContext.Provider>
  )
}
