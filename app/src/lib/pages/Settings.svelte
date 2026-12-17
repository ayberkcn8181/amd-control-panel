<script lang="ts">
  import Card from "../components/Card.svelte";
  import Integrations from "../components/Integrations.svelte";
  import Segmented from "../components/Segmented.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { api } from "../api";
  import { i18n, setLang, t, type Lang } from "../i18n/index.svelte";
  import { app } from "../store.svelte";

  const applyOnBoot = $derived(app.state?.config.apply_on_boot ?? true);
  const REFRESH = [500, 1000, 2000, 5000];
</script>

<div class="page">
  <div class="grid two">
    <Card title={t("settings.general")}>
      <div>
        <div class="setting">
          <span>{t("settings.language")}</span>
          <Segmented
            label={t("settings.language")}
            options={[{ value: "tr", label: "Türkçe" }, { value: "en", label: "English" }]}
            value={i18n.lang}
            onselect={(l) => setLang(l as Lang)}
          />
        </div>
        <div class="setting">
          <span>{t("settings.refresh")}</span>
          <select value={app.refreshMs} onchange={(e) => app.setRefresh(Number(e.currentTarget.value))}>
            {#each REFRESH as ms}<option value={ms}>{ms < 1000 ? `${ms} ms` : `${ms / 1000} s`}</option>{/each}
          </select>
        </div>
        <div class="setting">
          <div class="label">
            <span>{t("settings.apply_on_boot")}</span>
            <span class="hint">{t("settings.apply_on_boot_hint")}</span>
          </div>
          <Toggle
            checked={applyOnBoot}
            label={t("settings.apply_on_boot")}
            disabled={!app.daemon.connected || app.busy}
            onchange={(v) => app.run(() => api.setApplyOnBoot(v))}
          />
        </div>
      </div>
    </Card>

    <Card title={t("settings.daemon")}>
      <div>
        <div class="setting">
          <span>{t("settings.daemon")}</span>
          <span class="status" class:ok={app.daemon.connected}>
            <span aria-hidden="true">{app.daemon.connected ? "●" : "○"}</span>
            {app.daemon.connected ? t("settings.daemon_connected", { v: app.daemon.version ?? "?" }) : t("settings.daemon_disconnected")}
          </span>
        </div>
        <div class="setting">
          <span>ryzenadj</span>
          <span class="muted">
            {app.system?.ryzenadj.working ? "✓" : app.system?.ryzenadj.installed ? (app.system.ryzenadj.error ?? "—") : t("power.ryzenadj_missing")}
          </span>
        </div>
      </div>
    </Card>
  </div>

  <Integrations />

  <Card title={t("settings.about")}>
    <p class="muted">{t("settings.about_body")}</p>
    <p class="muted num">amdcp {app.system?.daemon_version ?? "0.2.0"} · GPL-3.0-or-later</p>
  </Card>
</div>

<style>
  .status {
    color: var(--muted);
  }
  .status.ok span {
    color: var(--ok);
  }
</style>
