import { useState, type FormEvent } from "react";
import { Archive, Eye, EyeOff, KeyRound, Lock, ShieldCheck } from "lucide-react";
import { api } from "../api/client";

interface AuthPageProps {
  initialized: boolean;
  onAuthenticated: () => void;
}

export function AuthPage({ initialized, onAuthenticated }: AuthPageProps) {
  const [password, setPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [rememberMe, setRememberMe] = useState(true);
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);

    if (!password.trim()) {
      setError("请输入访问密码");
      return;
    }
    if (!initialized) {
      if (password.trim().length < 6) {
        setError("访问密码长度至少为 6 位");
        return;
      }
      if (password !== confirmPassword) {
        setError("两次输入的密码不一致");
        return;
      }
    }

    setSubmitting(true);
    try {
      if (initialized) {
        await api.login(password, rememberMe);
      } else {
        await api.setupPassword(password, rememberMe);
      }
      onAuthenticated();
    } catch (err) {
      setError(err instanceof Error ? err.message : "验证失败，请重试");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="min-h-[100dvh] grid grid-cols-1 lg:grid-cols-12 bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Left architectural identity column */}
      <aside className="lg:col-span-5 flex flex-col justify-between p-8 sm:p-12 border-b lg:border-b-0 lg:border-r border-[var(--border-rule)] bg-[var(--bg-canvas)]">
        <div className="flex items-center gap-3">
          <div className="h-9 w-9 rounded-lg bg-[var(--accent)] text-white flex items-center justify-center shrink-0">
            <Archive className="h-5 w-5" />
          </div>
          <div>
            <div className="text-lg font-semibold tracking-tight leading-none">DocVault</div>
            <div className="text-xs text-[var(--text-secondary)] mt-1">通用文档与影像知识库</div>
          </div>
        </div>

        <div className="my-10 lg:my-0 max-w-md">
          <h1 className="text-2xl sm:text-3xl font-semibold tracking-[-0.025em] leading-snug text-[var(--text-primary)]">
            {initialized ? "验证访问密码后进入仓库" : "初始化你的私有文档仓库"}
          </h1>
          <p className="mt-3 text-sm text-[var(--text-secondary)] leading-relaxed">
            {initialized
              ? "全部文档、原始图片、分类目录与 AI 检索接口均受会话鉴权保护。验证通过后即可上传、归类与检索任意格式文件。"
              : "检测到这是首次启动。请设置一个访问密码（至少 6 位），该密码将以 Argon2id 哈希安全存储在 PostgreSQL 中，此后所有访问均需通过验证。"}
          </p>

          <dl className="mt-8 space-y-3 border-t border-[var(--border-rule)] pt-6 text-sm">
            <div className="flex items-start gap-3">
              <ShieldCheck className="h-4 w-4 text-[var(--status-ready)] mt-0.5 shrink-0" />
              <div>
                <dt className="font-medium text-[var(--text-primary)]">全链路受控访问</dt>
                <dd className="text-[var(--text-secondary)] text-xs mt-0.5">
                  未解锁前不会加载任何文件清单、缩略图或下载流，并启用 IP 防爆破限流。
                </dd>
              </div>
            </div>
            <div className="flex items-start gap-3">
              <KeyRound className="h-4 w-4 text-[var(--accent)] mt-0.5 shrink-0" />
              <div>
                <dt className="font-medium text-[var(--text-primary)]">格式无关 · 多维归类 · AI 混合检索</dt>
                <dd className="text-[var(--text-secondary)] text-xs mt-0.5">
                  支持文档、图片、表格、压缩包及任意二进制文件，结合树形目录与语义问答。
                </dd>
              </div>
            </div>
          </dl>
        </div>

        <div className="text-xs text-[var(--text-tertiary)] font-mono">
          Rust · Axum · PostgreSQL · pgvector
        </div>
      </aside>

      {/* Right unlock sheet */}
      <main className="lg:col-span-7 flex items-center justify-center p-6 sm:p-12 bg-[var(--bg-surface)]">
        <div className="w-full max-w-sm">
          <div className="flex items-center gap-2.5 mb-6">
            <div className="h-10 w-10 rounded-lg bg-[var(--bg-subtle)] flex items-center justify-center text-[var(--text-primary)]">
              <Lock className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-lg font-semibold tracking-tight">
                {initialized ? "解锁仓库" : "设置初始访问密码"}
              </h2>
              <p className="text-xs text-[var(--text-secondary)]">
                {initialized ? "请输入访问密码继续" : "设置完成后将自动解锁进入工作台"}
              </p>
            </div>
          </div>

          <form onSubmit={handleSubmit} className="space-y-4">
            <div>
              <label
                htmlFor="vault-password"
                className="block text-sm font-medium text-[var(--text-primary)] mb-1.5"
              >
                {initialized ? "访问密码" : "新访问密码"}
              </label>
              <div className="relative">
                <input
                  id="vault-password"
                  type={showPassword ? "text" : "password"}
                  autoComplete={initialized ? "current-password" : "new-password"}
                  autoFocus
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder={initialized ? "输入访问密码" : "至少 6 位字符"}
                  className="w-full h-11 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3.5 pr-11 text-sm text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)]"
                />
                <button
                  type="button"
                  onClick={() => setShowPassword((v) => !v)}
                  aria-label={showPassword ? "隐藏密码" : "显示密码"}
                  className="absolute right-1.5 top-1/2 -translate-y-1/2 h-8 w-8 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
                >
                  {showPassword ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                </button>
              </div>
            </div>

            {!initialized && (
              <div>
                <label
                  htmlFor="vault-password-confirm"
                  className="block text-sm font-medium text-[var(--text-primary)] mb-1.5"
                >
                  确认访问密码
                </label>
                <input
                  id="vault-password-confirm"
                  type={showPassword ? "text" : "password"}
                  autoComplete="new-password"
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  placeholder="再次输入密码以确认"
                  className="w-full h-11 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3.5 text-sm text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)]"
                />
              </div>
            )}

            <label className="flex items-center gap-2 text-sm text-[var(--text-secondary)] select-none cursor-pointer">
              <input
                type="checkbox"
                checked={rememberMe}
                onChange={(e) => setRememberMe(e.target.checked)}
                className="h-4 w-4 rounded border-[var(--border-strong)] accent-[var(--accent)]"
              />
              保持本设备 30 天内免重复输入
            </label>

            {error && (
              <div
                role="alert"
                className="rounded-lg border border-[var(--status-error)]/30 bg-[var(--status-error-bg)] px-3.5 py-2.5 text-sm text-[var(--status-error)]"
              >
                {error}
              </div>
            )}

            <button
              type="submit"
              disabled={submitting}
              className="w-full h-11 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] active:translate-y-[0.5px] disabled:opacity-60 text-white font-medium text-sm cursor-pointer"
            >
              {submitting
                ? "验证中..."
                : initialized
                  ? "验证并进入仓库"
                  : "完成初始化并进入"}
            </button>
          </form>
        </div>
      </main>
    </div>
  );
}
