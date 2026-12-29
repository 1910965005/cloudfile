import { Save, UploadCloud } from "lucide-react";
import { type FormEvent, useState } from "react";

import { useToast } from "../app/ToastProvider";
import { SettingsNav } from "../components/SettingsNav";
import {
  readUploadPreferences,
  saveUploadPreferences,
  type PreferredUploadMode,
} from "../features/uploads/preferences";

export function UploadSettingsPage() {
  const toast = useToast();
  const [uploadPrefs, setUploadPrefs] = useState(() => readUploadPreferences());

  function handleSaveUploadPrefs(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const normalized = saveUploadPreferences(uploadPrefs);
    setUploadPrefs(normalized);
    toast.notify("上传偏好已保存", "success");
  }

  return (
    <section className="page-stack" aria-labelledby="uploads-settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Uploads</p>
          <h1 id="uploads-settings-title">上传偏好</h1>
          <p className="page-desc">保存在当前浏览器，作为上传队列的默认设置。</p>
        </div>
      </header>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <UploadCloud size={20} />
          </div>
          <div>
            <h2>默认上传行为</h2>
            <p>新建上传任务时使用的模式和分片并发数</p>
          </div>
        </div>
        <form className="dialog-form" onSubmit={handleSaveUploadPrefs}>
          <label>
            <span>默认上传方式</span>
            <select
              aria-label="默认上传方式"
              value={uploadPrefs.mode}
              onChange={(event) =>
                setUploadPrefs((current) => ({
                  ...current,
                  mode: event.target.value as PreferredUploadMode,
                }))
              }
            >
              <option value="auto">自动（服务端策略）</option>
              <option value="proxy">服务端中转</option>
              <option value="direct">客户端直传</option>
            </select>
          </label>
          <label>
            <span>分片并发数（1-8）</span>
            <input
              aria-label="分片并发数"
              type="number"
              min={1}
              max={8}
              value={uploadPrefs.concurrency}
              onChange={(event) =>
                setUploadPrefs((current) => ({
                  ...current,
                  concurrency: Number(event.target.value),
                }))
              }
            />
          </label>
          <div className="settings-card-footer">
            <button className="button primary" type="submit">
              <Save size={16} />
              保存偏好
            </button>
          </div>
        </form>
      </article>
    </section>
  );
}
