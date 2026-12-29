import { useEffect, useState } from "react";
import { toast } from "sonner";
import {
  ShieldCheck,
  Trash2,
  Upload,
  Search,
  FolderOpen,
  RefreshCw,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { SelectField, SelectOption } from "@/components/ui/select-field";
import { call, native } from "@/lib/api";

interface TrustedCertificate {
  host: string;
  port: number;
  sha256: string;
  pem: string;
  note: string;
  addedAt: string;
}

interface IgnoredHost {
  host: string;
  port: number;
  ignoreInvalidCert: boolean;
  ignoreHostnameMismatch: boolean;
  note: string;
  addedAt: string;
}

interface CustomCa {
  id: string;
  label: string;
  pem: string;
  sha256: string;
  addedAt: string;
}

interface TlsTrustStore {
  trustedCerts: TrustedCertificate[];
  ignoredHosts: IgnoredHost[];
  customCas: CustomCa[];
}

interface CertificateProbeInfo {
  host: string;
  port: number;
  sha256: string;
  pem: string;
  byteLen: number;
  trusted: boolean;
  whitelisted: boolean;
}

interface PortableStatus {
  portable: boolean;
  dataDir: string;
  archiveDir: string;
}

const emptyStore: TlsTrustStore = {
  trustedCerts: [],
  ignoredHosts: [],
  customCas: [],
};

export function TlsTrustSettings() {
  const [store, setStore] = useState<TlsTrustStore>(emptyStore);
  const [portable, setPortable] = useState<PortableStatus | null>(null);
  const [busy, setBusy] = useState(false);

  const [probeHost, setProbeHost] = useState("");
  const [probePort, setProbePort] = useState("993");
  const [probeMode, setProbeMode] = useState("tls");
  const [probeNote, setProbeNote] = useState("");
  const [probeResult, setProbeResult] = useState<CertificateProbeInfo | null>(
    null,
  );

  const [whitelistHost, setWhitelistHost] = useState("");
  const [whitelistPort, setWhitelistPort] = useState("993");
  const [whitelistNote, setWhitelistNote] = useState("");
  const [ignoreInvalid, setIgnoreInvalid] = useState(true);
  const [ignoreHostname, setIgnoreHostname] = useState(true);

  const [caLabel, setCaLabel] = useState("");
  const [caPem, setCaPem] = useState("");

  async function loadAll() {
    if (!native) return;
    try {
      const [trust, mode] = await Promise.all([
        call<TlsTrustStore>("get_tls_trust_store"),
        call<PortableStatus>("get_portable_status"),
      ]);
      setStore(trust);
      setPortable(mode);
    } catch (error) {
      toast.error(`读取证书信任设置失败：${String(error)}`);
    }
  }

  useEffect(() => {
    void loadAll();
  }, []);

  async function handleProbe() {
    const host = probeHost.trim();
    const port = Number.parseInt(probePort, 10);
    if (!host || !Number.isFinite(port) || port <= 0 || port > 65535) {
      toast.error("请输入有效的服务器地址与端口号（1–65535）");
      return;
    }
    setBusy(true);
    setProbeResult(null);
    try {
      const info = await call<CertificateProbeInfo>(
        "probe_server_certificate",
        {
          host,
          port,
          mode: probeMode,
        },
      );
      setProbeResult(info);
      toast.success("已成功读取远端服务器证书");
    } catch (error) {
      toast.error(`获取证书失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleTrustProbe() {
    if (!probeResult) return;
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("trust_server_certificate", {
        host: probeResult.host,
        port: probeResult.port,
        sha256: probeResult.sha256,
        pem: probeResult.pem,
        note: probeNote.trim() || "应用内探测信任",
      });
      setStore(next);
      setProbeResult({ ...probeResult, trusted: true });
      toast.success(
        probeResult.whitelisted
          ? `已固定信任 ${probeResult.host}:${probeResult.port} 的证书（指纹校验优先于白名单，白名单不再跳过校验）`
          : `已信任 ${probeResult.host}:${probeResult.port} 的证书`,
      );
    } catch (error) {
      toast.error(`信任证书失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleWhitelistProbe() {
    if (!probeResult) return;
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("add_ssl_whitelist_host", {
        host: probeResult.host,
        port: probeResult.port,
        ignoreInvalidCert: true,
        ignoreHostnameMismatch: true,
        note: probeNote.trim() || "从证书探测加入白名单",
      });
      setStore(next);
      setProbeResult({ ...probeResult, whitelisted: true });
      toast.success(
        `已将 ${probeResult.host}:${probeResult.port} 加入 SSL 忽略白名单`,
      );
    } catch (error) {
      toast.error(`加入白名单失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleAddWhitelist() {
    const host = whitelistHost.trim();
    const port = Number.parseInt(whitelistPort, 10);
    if (!host || !Number.isFinite(port) || port <= 0 || port > 65535) {
      toast.error("请输入有效的服务器地址与端口号（1–65535）");
      return;
    }
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("add_ssl_whitelist_host", {
        host,
        port,
        ignoreInvalidCert: ignoreInvalid,
        ignoreHostnameMismatch: ignoreHostname,
        note: whitelistNote.trim(),
      });
      setStore(next);
      setWhitelistHost("");
      setWhitelistNote("");
      toast.success(`已将 ${host}:${port} 加入 SSL 错误忽略白名单`);
    } catch (error) {
      toast.error(`添加白名单失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleRemoveTrusted(host: string, port: number) {
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("remove_trusted_certificate", {
        host,
        port,
      });
      setStore(next);
      if (
        probeResult &&
        probeResult.host === host &&
        probeResult.port === port
      ) {
        setProbeResult({ ...probeResult, trusted: false });
      }
      toast.success(`已移除 ${host}:${port} 的信任证书`);
    } catch (error) {
      toast.error(`移除失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleRemoveWhitelist(host: string, port: number) {
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("remove_ssl_whitelist_host", {
        host,
        port,
      });
      setStore(next);
      if (
        probeResult &&
        probeResult.host === host &&
        probeResult.port === port
      ) {
        setProbeResult({ ...probeResult, whitelisted: false });
      }
      toast.success(`已移除 ${host}:${port} 的白名单规则`);
    } catch (error) {
      toast.error(`移除失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleImportCa() {
    if (!caLabel.trim() || !caPem.trim()) {
      toast.error("请填写根证书名称并粘贴 PEM 内容");
      return;
    }
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("import_custom_ca_cert", {
        label: caLabel.trim(),
        pem: caPem.trim(),
      });
      setStore(next);
      setCaLabel("");
      setCaPem("");
      toast.success("自定义根证书已导入");
    } catch (error) {
      toast.error(`导入根证书失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function handleRemoveCa(id: string) {
    setBusy(true);
    try {
      const next = await call<TlsTrustStore>("remove_custom_ca_cert", { id });
      setStore(next);
      toast.success("已删除自定义根证书");
    } catch (error) {
      toast.error(`删除失败：${String(error)}`);
    } finally {
      setBusy(false);
    }
  }

  function handleSelectCaFile(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (!file) return;
    if (!caLabel.trim()) {
      setCaLabel(file.name.replace(/\.(pem|crt|cer)$/i, ""));
    }
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        setCaPem(reader.result);
      }
    };
    reader.readAsText(file);
    event.target.value = "";
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2 text-base">
          <ShieldCheck className="size-4" />
          安全、证书信任与 SSL 白名单
        </CardTitle>
        <CardDescription>
          仅对以下明确配置的主机与端口生效，绝不全局关闭 TLS/SSL 校验。
          {portable && (
            <span className="mt-1 block text-xs text-muted-foreground">
              当前运行模式：
              {portable.portable
                ? "绿色便携模式（数据随程序目录保存）"
                : "标准安装模式"}
              {" · "}存档路径：{portable.archiveDir}
            </span>
          )}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-6">
        {portable?.portable && (
          <div className="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs leading-relaxed text-amber-900 dark:text-amber-200">
            <span className="font-medium">便携模式安全提示：</span>
            为支持整包拷贝迁移，凭据库主密钥 <code>.vault.key</code> 与加密库
            <code>credentials.vault</code> 同时保存在 <code>data/</code>
            目录内。请妥善保管整个便携目录，<strong>切勿</strong>
            将其直接上传到公开网盘、共享文件夹或代码仓库。
          </div>
        )}
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="outline"
            disabled={busy || !native}
            onClick={() => {
              void call<string>("open_readable_emails_dir")
                .then((dir) => toast.success(`已打开中文可读邮件目录：${dir}`))
                .catch((e) => toast.error(String(e)));
            }}
          >
            <FolderOpen className="mr-1 size-4" />
            打开中文邮件目录（data/emails）
          </Button>
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !native}
            onClick={() => {
              setBusy(true);
              void call<number>("sync_readable_emails_now")
                .then((count) =>
                  toast.success(
                    `已补全 ${count} 封中文可读邮件副本（不影响底层数据）`,
                  ),
                )
                .catch((e) => toast.error(`补全失败：${String(e)}`))
                .finally(() => setBusy(false));
            }}
          >
            <RefreshCw className="mr-1 size-4" />
            立即补全可读邮件
          </Button>
        </div>
        {/* 1. 探测并信任远端服务器证书 */}
        <section className="space-y-3 rounded-lg border p-3">
          <div className="text-sm font-medium">探测并信任服务器证书</div>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-12">
            <Input
              className="sm:col-span-5"
              placeholder="服务器地址（如 mail.internal.local）"
              value={probeHost}
              onChange={(e) => setProbeHost(e.target.value)}
            />
            <Input
              className="sm:col-span-2"
              placeholder="端口"
              value={probePort}
              onChange={(e) => setProbePort(e.target.value)}
            />
            <SelectField
              className="sm:col-span-3"
              value={probeMode}
              onValueChange={setProbeMode}
            >
              <SelectOption value="tls">
                直接 SSL/TLS (993/995/465)
              </SelectOption>
              <SelectOption value="imap_starttls">
                IMAP STARTTLS (143)
              </SelectOption>
              <SelectOption value="pop_starttls">POP3 STLS (110)</SelectOption>
              <SelectOption value="smtp_starttls">
                SMTP STARTTLS (587/25)
              </SelectOption>
            </SelectField>
            <Button
              className="sm:col-span-2"
              variant="secondary"
              disabled={busy || !native}
              onClick={() => void handleProbe()}
            >
              <Search className="mr-1 size-4" />
              获取证书
            </Button>
          </div>
          {probeResult && (
            <div className="space-y-2 rounded-md bg-muted/50 p-3 text-xs">
              <div>
                <span className="font-medium">目标：</span>
                {probeResult.host}:{probeResult.port}（{probeResult.byteLen}
                字节）
              </div>
              <div className="break-all font-mono">
                <span className="font-sans font-medium">SHA-256 指纹：</span>
                {probeResult.sha256}
              </div>
              <div className="flex flex-wrap items-center gap-2 pt-1">
                <Input
                  className="max-w-xs"
                  placeholder="可选备注（如 公司内网邮箱）"
                  value={probeNote}
                  onChange={(e) => setProbeNote(e.target.value)}
                />
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => void handleTrustProbe()}
                >
                  {probeResult.trusted
                    ? "重新固定信任此证书"
                    : "信任此证书（推荐）"}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy || probeResult.trusted}
                  title={
                    probeResult.trusted
                      ? "已启用证书指纹固定信任；如需改为白名单，请先移除固定证书记录"
                      : undefined
                  }
                  onClick={() => void handleWhitelistProbe()}
                >
                  {probeResult.trusted
                    ? "已固定指纹（不可加白名单）"
                    : probeResult.whitelisted
                      ? "已在忽略白名单中"
                      : "加入 SSL 忽略白名单"}
                </Button>
              </div>
              <p className="text-[11px] text-muted-foreground">
                说明：IMAP、POP3 与 HTTPS 代理在握手后强制校验 SHA-256
                指纹（白名单无法跳过已固定指纹）；SMTP 与 EWS 仅注入已固定证书
                PEM 或自定义 CA 作为信任根，不静默放宽校验。
              </p>
            </div>
          )}
        </section>

        {/* 2. 已信任证书列表 */}
        <section className="space-y-2">
          <div className="text-sm font-medium">
            已信任证书（指纹固定，{store.trustedCerts.length}）
          </div>
          {store.trustedCerts.length === 0 ? (
            <p className="text-xs text-muted-foreground">
              暂无已固定的服务器证书。
            </p>
          ) : (
            <div className="space-y-2">
              {store.trustedCerts.map((item) => (
                <div
                  key={`${item.host}:${item.port}`}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-md border p-2.5 text-xs"
                >
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="font-medium">
                      {item.host}:{item.port}
                      {item.note && (
                        <span className="ml-2 font-normal text-muted-foreground">
                          {item.note}
                        </span>
                      )}
                    </div>
                    <div className="break-all font-mono text-[11px] text-muted-foreground">
                      SHA-256: {item.sha256}
                    </div>
                  </div>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() =>
                      void handleRemoveTrusted(item.host, item.port)
                    }
                  >
                    <Trash2 className="size-4" />
                  </Button>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* 3. 忽略 SSL 错误白名单 */}
        <section className="space-y-3">
          <div className="text-sm font-medium">
            忽略 SSL/证书错误白名单（{store.ignoredHosts.length}）
          </div>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-12">
            <Input
              className="sm:col-span-4"
              placeholder="域名或 IP"
              value={whitelistHost}
              onChange={(e) => setWhitelistHost(e.target.value)}
            />
            <Input
              className="sm:col-span-2"
              placeholder="端口"
              value={whitelistPort}
              onChange={(e) => setWhitelistPort(e.target.value)}
            />
            <Input
              className="sm:col-span-4"
              placeholder="备注（可选）"
              value={whitelistNote}
              onChange={(e) => setWhitelistNote(e.target.value)}
            />
            <Button
              className="sm:col-span-2"
              variant="secondary"
              disabled={busy || !native}
              onClick={() => void handleAddWhitelist()}
            >
              加入白名单
            </Button>
          </div>
          <div className="flex flex-wrap gap-4 text-xs">
            <Label className="flex items-center gap-2 font-normal">
              <Checkbox
                checked={ignoreInvalid}
                onCheckedChange={(v) => setIgnoreInvalid(v === true)}
              />
              忽略无效/自签名/过期证书
            </Label>
            <Label className="flex items-center gap-2 font-normal">
              <Checkbox
                checked={ignoreHostname}
                onCheckedChange={(v) => setIgnoreHostname(v === true)}
              />
              忽略域名不匹配
            </Label>
          </div>
          {store.ignoredHosts.length > 0 && (
            <div className="space-y-2">
              {store.ignoredHosts.map((item) => (
                <div
                  key={`${item.host}:${item.port}`}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-md border p-2.5 text-xs"
                >
                  <div className="space-y-0.5">
                    <div className="font-medium">
                      {item.host}:{item.port}
                      {item.note && (
                        <span className="ml-2 font-normal text-muted-foreground">
                          {item.note}
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-muted-foreground">
                      {item.ignoreInvalidCert
                        ? "忽略无效/自签名证书"
                        : "校验有效性"}
                      {" · "}
                      {item.ignoreHostnameMismatch
                        ? "忽略域名不匹配"
                        : "校验域名"}
                    </div>
                  </div>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() =>
                      void handleRemoveWhitelist(item.host, item.port)
                    }
                  >
                    <Trash2 className="size-4" />
                  </Button>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* 4. 导入自定义根证书（CA） */}
        <section className="space-y-3 rounded-lg border p-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="text-sm font-medium">
              自定义根证书 CA（{store.customCas.length}）
            </div>
            <Label className="inline-flex cursor-pointer items-center gap-1 text-xs font-normal text-primary hover:underline">
              <Upload className="size-3.5" />
              选择 PEM/CRT 文件
              <Input
                type="file"
                accept=".pem,.crt,.cer"
                className="sr-only"
                onChange={handleSelectCaFile}
              />
            </Label>
          </div>
          <Input
            placeholder="根证书名称（如 公司内部 CA）"
            value={caLabel}
            onChange={(e) => setCaLabel(e.target.value)}
          />
          <Textarea
            className="min-h-20 w-full font-mono text-xs"
            placeholder="-----BEGIN CERTIFICATE-----&#10;...&#10;-----END CERTIFICATE-----"
            value={caPem}
            onChange={(e) => setCaPem(e.target.value)}
          />
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !native}
            onClick={() => void handleImportCa()}
          >
            导入根证书
          </Button>
          {store.customCas.length > 0 && (
            <div className="space-y-2 pt-1">
              {store.customCas.map((ca) => (
                <div
                  key={ca.id}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-md border p-2.5 text-xs"
                >
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="font-medium">{ca.label}</div>
                    <div className="break-all font-mono text-[11px] text-muted-foreground">
                      SHA-256: {ca.sha256}
                    </div>
                  </div>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => void handleRemoveCa(ca.id)}
                  >
                    <Trash2 className="size-4" />
                  </Button>
                </div>
              ))}
            </div>
          )}
        </section>
      </CardContent>
    </Card>
  );
}
