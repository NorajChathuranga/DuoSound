import { ShieldCheck, FlaskConical, Cpu, CircleHelp } from "lucide-react";

import type { EvidenceLabel } from "../types/commands";
import { Badge, type BadgeTone } from "./Badge";

const EVIDENCE_STYLES: Record<
  EvidenceLabel,
  { tone: BadgeTone; icon: typeof ShieldCheck; description: string }
> = {
  "VERIFIED-HW": {
    tone: "success",
    icon: ShieldCheck,
    description: "Observed on physical hardware",
  },
  AUTOMATED: {
    tone: "info",
    icon: Cpu,
    description: "Automated test without audio hardware",
  },
  SIMULATED: {
    tone: "accent",
    icon: FlaskConical,
    description: "Fake or loopback test double",
  },
  UNVERIFIED: {
    tone: "warning",
    icon: CircleHelp,
    description: "Not tested yet — never counted as working",
  },
};

export function EvidenceBadge({ label }: { label: EvidenceLabel }) {
  const style = EVIDENCE_STYLES[label];
  const Icon = style.icon;
  return (
    <Badge tone={style.tone} className="font-mono">
      <Icon className="h-3.5 w-3.5" aria-hidden="true" />
      {label}
    </Badge>
  );
}

export function evidenceDescription(label: EvidenceLabel): string {
  return EVIDENCE_STYLES[label].description;
}
