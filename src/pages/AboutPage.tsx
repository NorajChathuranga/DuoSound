import { useEffect, useState } from "react";
import { BookOpen, Info, ShieldCheck } from "lucide-react";

import { Badge } from "../components/Badge";
import { Card } from "../components/Card";
import { EvidenceBadge } from "../components/EvidenceBadge";
import { LoadingState } from "../components/LoadingState";
import { PageHeader } from "../components/PageHeader";
import { StatusRow } from "../components/StatusRow";
import { useErrorReporter } from "../context/ErrorContext";
import { getAboutInfo, toBackendError } from "../services/backend";
import type { AboutInfo } from "../types/commands";

export function AboutPage() {
  const { reportError } = useErrorReporter();
  const [about, setAbout] = useState<AboutInfo | null>(null);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    let active = true;
    getAboutInfo()
      .then((info) => {
        if (active) setAbout(info);
      })
      .catch((cause) => {
        if (active) {
          setError(cause);
          reportError(cause, "Could not load About information");
        }
      });
    return () => {
      active = false;
    };
  }, [reportError]);

  return (
    <div>
      <PageHeader
        title="About"
        description="DuoSound version, evidence rules and documentation locations."
      />

      {!about && !error && (
        <Card>
          <LoadingState />
        </Card>
      )}

      {error !== null && !about && (
        <Card className="border-rose-500/30">
          <p className="text-sm text-rose-200">{toBackendError(error).message}</p>
        </Card>
      )}

      {about && (
        <div className="space-y-5">
          <Card
            title={about.appName}
            description={about.description}
            icon={<Info className="h-5 w-5" aria-hidden="true" />}
            actions={<Badge tone="info">v{about.appVersion}</Badge>}
          >
            <dl>
              <StatusRow label="Version" value={about.appVersion} />
              <StatusRow label="Tauri" value={about.tauriVersion} />
              <StatusRow label="Platform" value={`${about.os} · ${about.arch}`} />
              <StatusRow label="Log directory" value={about.logDir} mono />
              <StatusRow label="Log file pattern" value={about.logFilePattern} mono />
            </dl>
          </Card>

          <Card
            title="Evidence labels"
            description="Every status claim in DuoSound carries one of these labels. Compilation is never evidence that audio works."
            icon={<ShieldCheck className="h-5 w-5" aria-hidden="true" />}
          >
            <ul className="space-y-3">
              {about.evidenceLabels.map((item) => (
                <li key={item.label} className="flex flex-col gap-1.5 sm:flex-row sm:items-center sm:gap-4">
                  <span className="w-40 shrink-0">
                    <EvidenceBadge label={item.label} />
                  </span>
                  <span className="text-sm text-slate-300">{item.meaning}</span>
                </li>
              ))}
            </ul>
          </Card>

          <Card
            title="Documentation"
            description="Repository paths (relative to the project root)."
            icon={<BookOpen className="h-5 w-5" aria-hidden="true" />}
          >
            <dl>
              {about.docs.map((doc) => (
                <StatusRow key={doc.path} label={doc.label} value={doc.path} mono />
              ))}
            </dl>
          </Card>
        </div>
      )}
    </div>
  );
}
