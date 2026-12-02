import "./globals.css";
import {Metadata} from "next";
import {PorscheNext, PlexSans, PlexMono} from "@/lib/fonts";
import clsx from "clsx";
import Script from "next/script";
import React from "react";
import {AccessGate} from "@/components/Access/AccessGate";
import {Reporting} from "@/components/Reporting/Reporting";

export const metadata: Metadata = {
  title: "Workbook",
  description: "Technical service reference for exotic vehicles",
};

export default function RootLayout({
                                     children,
                                   }: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html lang="en" className={`${PorscheNext.variable} ${PlexSans.variable} ${PlexMono.variable}`}>
    <body className={clsx(`font-sans text-ink bg-paper antialiased`)}>
    <Reporting/>
    <AccessGate>{children}</AccessGate>
    </body>
    </html>
  );
}
