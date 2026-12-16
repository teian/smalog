import {
  Activity,
  Bell,
  ChartNoAxesCombined,
  RadioTower,
  Terminal,
  type LucideIcon,
} from "lucide-react";
import type { MouseEvent } from "react";
import { buttonVariants } from "@/components/ui/button";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";

export type DashboardSection =
  | "energy"
  | "events"
  | "device"
  | "grid"
  | "system";

const ITEMS: Array<{
  id: DashboardSection;
  label:
    | "energyData"
    | "events"
    | "deviceStatistics"
    | "gridQuality"
    | "system";
  icon: LucideIcon;
}> = [
  { id: "energy", label: "energyData", icon: ChartNoAxesCombined },
  { id: "events", label: "events", icon: Bell },
  { id: "device", label: "deviceStatistics", icon: Activity },
  { id: "grid", label: "gridQuality", icon: RadioTower },
  { id: "system", label: "system", icon: Terminal },
];

export function DashboardNavigation({
  active,
  hrefFor,
  onNavigate,
}: {
  active: DashboardSection;
  hrefFor: (section: DashboardSection) => string;
  onNavigate: (event: MouseEvent<HTMLAnchorElement>, section: DashboardSection) => void;
}) {
  const { t } = useI18n();

  const navigation = (
    <nav aria-label={t("dataNavigation")}>
      <div className="grid grid-cols-2 gap-2 lg:flex lg:flex-col">
        {ITEMS.map(({ id, label, icon: Icon }) => (
          <a
            key={id}
            href={hrefFor(id)}
            aria-current={active === id ? "page" : undefined}
            onClick={(event) => onNavigate(event, id)}
            className={cn(
              buttonVariants({ variant: active === id ? "default" : "ghost" }),
              "h-auto min-h-12 justify-start whitespace-normal px-3 py-2 text-left",
              active !== id && "text-muted-foreground",
            )}
          >
            <Icon data-icon="inline-start" aria-hidden="true" />
            <span>{t(label)}</span>
          </a>
        ))}
      </div>
    </nav>
  );

  return (
    <>
      <div className="lg:hidden">
        <p className="mb-2 text-xs font-medium uppercase tracking-wider text-muted-foreground">
          {t("dataAreas")}
        </p>
        {navigation}
      </div>
      <aside className="hidden lg:block">
        <div className="sticky top-6 rounded-lg border bg-card p-3 shadow-xs">
          <p className="mb-3 px-3 text-xs font-medium uppercase tracking-wider text-muted-foreground">
            {t("dataAreas")}
          </p>
          {navigation}
        </div>
      </aside>
    </>
  );
}
