import { dateLocale, t } from "@/lib/i18n";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import { version as buildVersion } from "../../package.json";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Download, RefreshCw, Github } from "lucide-react";
import { toast } from "sonner";
import { Button, ButtonLabel } from "./ui/button";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "./ui/card";
import { Badge } from "./ui/badge";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog";
import { Separator } from "./ui/separator";
import { Alert, AlertDescription } from "./ui/alert";
import { externalUrl, renderReleaseNotes } from "../lib/release-notes";

type CustomUpdateInfo = {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  name: string;
  body: string;
  publishedAt: string;
  releaseUrl: string;
  portableDownloadUrl: string;
  installerDownloadUrl: string;
  isPortable: boolean;
};

const repositoryUrl = "https://github.com/jdymss/anser-portable";
const releasePage = "https://github.com/jdymss/anser-portable/releases";

function initialDisplayVersion() {
  const build = String(import.meta.env.VITE_ANSER_BUILD_NUMBER || "").trim();
  return /^\d+$/.test(build) && Number(build) > 0
    ? `${buildVersion}-b${build}`
    : buildVersion;
}

type ExternalLinkErrorKey =
  | "update.openProjectRepositoryFailed"
  | "update.openReleasePageFailed";

type Phase = "idle" | "checking" | "available";

export function useAppUpdate() {
  const [update, setUpdate] = useState<CustomUpdateInfo | null>(null);
  const [version, setVersion] = useState(initialDisplayVersion);
  const [phase, setPhase] = useState<Phase>("idle");
  const [error, setError] = useState("");
  const [open, setOpen] = useState(false);
  const busy = useRef(false);
  const mounted = useRef(false);
  const native = isTauri();
  const preview = import.meta.env.DEV;

  const checkNow = useCallback(async () => {
    if (!native || busy.current) return;
    busy.current = true;
    setError("");
    setPhase("checking");
    try {
      const info = await invoke<CustomUpdateInfo>("check_custom_update");
      if (!mounted.current) return;
      if (info.currentVersion) setVersion(info.currentVersion);
      if (info.hasUpdate) {
        setUpdate(info);
        setPhase("available");
      } else {
        setUpdate(null);
        setPhase("idle");
      }
    } catch (e) {
      if (mounted.current) {
        setError(t("update.updatesFailed", { value0: String(e) }));
        setPhase((current) => (current === "available" ? current : "idle"));
      }
    } finally {
      busy.current = false;
    }
  }, [native]);

  useEffect(() => {
    mounted.current = true;
    let active = true;
    if (native) {
      void invoke<string>("get_app_display_version")
        .then((v) => {
          if (active && mounted.current && v) setVersion(v);
        })
        .catch(() => {});
    }
    const timer =
      native && !preview
        ? window.setTimeout(() => void checkNow(), 3000)
        : undefined;
    const interval =
      native && !preview
        ? window.setInterval(() => void checkNow(), 6 * 60 * 60 * 1000)
        : undefined;
    return () => {
      active = false;
      mounted.current = false;
      window.clearTimeout(timer);
      window.clearInterval(interval);
    };
  }, [checkNow, native, preview]);

  const openExternal = useCallback(
    async (rawUrl: string, errorKey: ExternalLinkErrorKey) => {
      const url = externalUrl(rawUrl) || releasePage;
      if (!native) return;
      try {
        await invoke("open_mail_link", { url });
      } catch (e) {
        toast.error(t(errorKey, { value0: String(e) }));
      }
    },
    [native],
  );

  return {
    update,
    version,
    phase,
    error,
    open,
    setOpen,
    native,
    preview,
    checkNow,
    openExternal,
  };
}
type Updates = ReturnType<typeof useAppUpdate>;

function ReleaseNotes({ body, native }: { body: string; native: boolean }) {
  const html = useMemo(() => renderReleaseNotes(body), [body]);
  const openLink = (event: MouseEvent<HTMLDivElement>) => {
    if (!native) return;
    const target = event.target;
    const anchor = target instanceof Element ? target.closest("a[href]") : null;
    if (!anchor || !event.currentTarget.contains(anchor)) return;
    event.preventDefault();
    const url = externalUrl(anchor.getAttribute("href") || "");
    if (url)
      void invoke("open_mail_link", { url }).catch((error) =>
        toast.error(
          t("update.openReleaseNotesLink", {
            value0: String(error),
          }),
        ),
      );
  };
  return (
    <div
      className="release-notes text-sm leading-relaxed"
      onClick={openLink}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}

function VersionNotes({
  info,
  native,
}: {
  info: CustomUpdateInfo;
  native: boolean;
}) {
  const date = new Date(info.publishedAt);
  const title = info.latestVersion.startsWith("v")
    ? info.latestVersion
    : `v${info.latestVersion}`;
  return (
    <Card>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
        <CardDescription>
          {info.name && <span>{info.name}</span>}
          {info.name && !Number.isNaN(date.getTime()) && " · "}
          {!Number.isNaN(date.getTime()) && (
            <time dateTime={info.publishedAt}>
              {date.toLocaleDateString(dateLocale(), {
                year: "numeric",
                month: "long",
                day: "numeric",
              })}
            </time>
          )}
        </CardDescription>
      </CardHeader>
      <CardContent>
        {info.body.trim() ? (
          <ReleaseNotes body={info.body} native={native} />
        ) : (
          <p className="text-sm text-muted-foreground">
            {t("update.noReleaseNotesAvailable")}
          </p>
        )}
      </CardContent>
    </Card>
  );
}

export function UpdateIndicator({ updates }: { updates: Updates }) {
  if (!updates.update) return null;
  return (
    <Button
      variant="secondary"
      size="icon-sm"
      aria-label={t("update.newVersionAvailableOpen")}
      title={t("update.anserAvailable", {
        value0: updates.update.latestVersion,
      })}
      onClick={() => updates.setOpen(true)}
    >
      <Download />
    </Button>
  );
}
export function UpdateSettings({
  updates,
  children,
}: {
  updates: Updates;
  children?: ReactNode;
}) {
  const checking = updates.phase === "checking";
  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("update.aboutUpdates")}</CardTitle>
        <CardDescription>
          {t("update.updatesPublishedGithubReleases")}
        </CardDescription>
        {updates.version && (
          <CardAction>
            <Badge variant="secondary" className="tabular-nums">
              v{updates.version}
            </Badge>
          </CardAction>
        )}
      </CardHeader>
      <CardContent className="flex flex-col gap-5">
        <div className="flex flex-wrap items-center gap-3">
          <Button
            variant={updates.update ? "outline" : "default"}
            aria-busy={checking}
            disabled={!updates.native || checking}
            onClick={() => {
              updates.setOpen(true);
              void updates.checkNow();
            }}
          >
            <RefreshCw
              data-icon="inline-start"
              className={checking ? "animate-spin" : undefined}
            />
            <ButtonLabel
              reserve={[t("update.updates"), t("update.checkingUpdates")]}
            >
              {checking ? t("update.checkingUpdates") : t("update.updates")}
            </ButtonLabel>
          </Button>
          <Button variant="ghost" asChild>
            <a
              href={repositoryUrl}
              target="_blank"
              rel="noopener noreferrer"
              onClick={(event) => {
                if (!updates.native) return;
                event.preventDefault();
                void updates.openExternal(
                  repositoryUrl,
                  "update.openProjectRepositoryFailed",
                );
              }}
            >
              <Github data-icon="inline-start" />
              {t("update.projectRepository")}
            </a>
          </Button>
          {updates.update && (
            <Button onClick={() => updates.setOpen(true)}>
              {t("update.viewUpdate")}
            </Button>
          )}
        </div>
        {children && (
          <>
            <Separator />
            {children}
          </>
        )}
      </CardContent>
    </Card>
  );
}
export function UpdateDialog({
  updates: u,
  blocked,
}: {
  updates: Updates;
  blocked: boolean;
}) {
  const info = u.update;
  const preferredUrl = info
    ? info.isPortable
      ? info.portableDownloadUrl || info.releaseUrl
      : info.installerDownloadUrl || info.releaseUrl
    : releasePage;
  const downloadLabel = info?.isPortable
    ? t("update.custom.downloadPortable")
    : t("update.custom.downloadInstaller");
  const upgradeHint = info?.isPortable
    ? t("update.custom.portableHint")
    : t("update.custom.installerHint");

  return (
    <Dialog open={u.open} onOpenChange={(value) => u.setOpen(value)}>
      <DialogContent className="flex max-h-[80vh] flex-col sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{t("update.center")}</DialogTitle>
          <DialogDescription>
            {info
              ? `${info.currentVersion} → ${info.latestVersion}`
              : t("update.currentVersion", { value0: u.version || "—" })}
          </DialogDescription>
        </DialogHeader>
        <div
          className="min-h-0 flex-1 overflow-y-auto"
          role="region"
          aria-label={t("update.history.title")}
        >
          {info ? (
            <div className="flex flex-col gap-3">
              <VersionNotes info={info} native={u.native} />
              <Alert>
                <AlertDescription>{upgradeHint}</AlertDescription>
              </Alert>
            </div>
          ) : (
            <p className="text-sm leading-relaxed">
              {u.phase === "checking"
                ? t("update.checkingUpdates")
                : u.error
                  ? t("update.informationTemporarilyUnavailable")
                  : t("update.noUpdatesAvailable")}
            </p>
          )}
        </div>
        {u.error && (
          <Alert variant="destructive">
            <AlertDescription>{u.error}</AlertDescription>
          </Alert>
        )}
        {blocked && (
          <Alert>
            <AlertDescription>
              {t("update.finishComposingCloseEditor")}
            </AlertDescription>
          </Alert>
        )}
        <DialogFooter>
          <Button
            variant="outline"
            onClick={() =>
              void u.openExternal(
                info?.releaseUrl || releasePage,
                "update.openReleasePageFailed",
              )
            }
            disabled={!u.native}
          >
            {t("update.openReleasePage")}
          </Button>
          {info && (
            <Button
              disabled={!u.native}
              onClick={() =>
                void u.openExternal(
                  preferredUrl,
                  "update.openReleasePageFailed",
                )
              }
            >
              <Download data-icon="inline-start" />
              {downloadLabel}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
