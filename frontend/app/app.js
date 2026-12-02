(() => {
  'use strict';

  const PROTOCOL_VERSION = 1;

  const I18N = {
    ZhCn: {
      filterAll: '全部平台',
      rangeToday: '今日',
      range7d: '近 7 天',
      range30d: '近 30 天',
      btnRefresh: '刷新',
      exportJson: '导出 JSON',
      exportCsv: '导出 CSV',
      btnSettings: '设置',
      kpiTotal: '总 Token 消耗',
      kpiCache: '双维缓存命中率',
      kpiCost: 'API 等效估算',
      kpiReqs: '有效执行与覆盖度',
      latestTurn: '最近一轮',
      cumulative: '累计均值',
      pricedCoverage: '已定价覆盖率',
      trendTitle: '日 Token 消耗趋势',
      heatmapTitle: '近 30 天活跃热力图',
      less: '低',
      more: '高',
      seriesCache: '缓存读取',
      seriesInput: '普通输入',
      seriesOutput: '输出',
      quotasTitle: '平台额度与 Credits 状态',
      awaitingReset: '已到预计重置时间，等待新活动',
      planRestrictedPrefix: '当前套餐无权限：',
      noData: '暂无数据',
      creditsLabel: 'Credits / 套餐',
      quota5h: '5小时窗口 (5h)',
      quota7d: '7天周额度 (7d)',
      tableTitle: '模型使用分布',
      colModel: '模型',
      colProvider: '平台',
      colReqs: '请求数',
      colInput: '普通输入',
      colCache: '缓存读取',
      colOutput: '输出 (含推理)',
      colCacheRate: '缓存命中',
      colCost: 'API 等效估算',
      unpricedLabel: '暂无公开费率',
      coverageComplete: '扫描完整',
      coveragePartial: '覆盖不足',
      coverageUnknown: '等待扫描',
      emptyModels: '当前筛选范围暂无记录。',
      settingsTitle: '偏好设置',
      themeLabel: '界面主题',
      themeDark: '黑曜石',
      themeLight: '青瓷霜',
      langLabel: '显示语言',
      placementLabel: '展示形态',
      placeTaskbar: '任务栏',
      placeDesktop: '桌面组件',
      placeFloating: '悬浮窗',
      taskbarPosLabel: '任务栏位置',
      taskbarLeft: '左侧',
      taskbarRight: '右侧',
      opacityLabel: '不透明度',
      cfgCodexEnabled: '监控 Codex',
      cfgAgEnabled: '监控 Antigravity',
      cfgAlwaysOnTop: '悬浮窗始终置顶',
      cfgClickThrough: '悬浮窗点击穿透',
      cfgStartOnLogin: 'Windows 开机自启动',
      cfgLowThreshold: '低额度告警阈值',
      remaining: '剩余',
      used: '已用',
      resetsIn: '重置倒计时',
      observedAt: '观测于',
      updatedPrefix: '更新于 ',
      devicesTitle: '设备列表与同步状态',
      allDevices: '全部设备',
      btnSyncNow: '立即同步',
      colDevice: '设备',
      colSyncStatus: '状态',
      colLastSync: '最近同步时间',
      colTodayTokens: '今日 Token',
      colRangeTokens: '所选区间 Token',
      deviceLocalBadge: '本机',
      statusLocal: '本机在线',
      statusSynced: '已同步',
      statusStale: '较久未同步',
      statusError: '同步异常',
      syncModeLocal: '仅本地模式',
      syncModeFolder: '目录同步',
      syncDevicesCount: '台设备',
      syncPublishedPrefix: '本机已发布于 ',
      syncSetupHint: '配置坚果云等本地同步文件夹后，可按设备汇总家里与工位电脑的用量与订阅进度。',
      btnConfigureSync: '去配置同步',
      syncSectionTitle: '坚果云 / 本地目录同步',
      cfgSyncEnabled: '启用多设备目录同步',
      cfgSyncDir: '同步文件夹',
      btnPickFolder: '选择文件夹...',
      syncDirUnset: '未选择（请选择坚果云同步目录）',
      cfgDeviceName: '本机设备名称',
      cfgGroupId: '同步组 ID',
      cfgGroupIdHint: '多台电脑保持一致即可自动配对（仅字母、数字、-、_）',
      cfgSyncCredits: '同步 Credits 余额与套餐',
      syncPrivacyNote: '仅同步脱敏汇总与额度，绝不含对话文本',
      updateSectionTitle: '自动更新与仓库',
      cfgRefreshPricing: '启动时联网刷新模型价格',
      cfgAutoUpdate: '启动时自动检查并更新',
      btnCheckUpdate: '检查更新',
      btnCheckingUpdate: '检查中...',
      btnApplyUpdate: '立即更新并重启',
      btnOpenRepo: 'GitHub 仓库',
      updateChecking: '正在检查 GitHub 最新稳定版...',
      updateUpToDate: '当前已是最新版本',
      updateAvailablePrefix: '发现新版本',
      updateCurrentLabel: '当前',
      updateDownloading: '正在下载并校验安装包',
      updateRestarting: '校验通过，正在重启应用更新...',
      updateFailedPrefix: '检查或更新失败：',
      filterDevicePrefix: '仅看设备：',
      justNow: '刚刚',
      minsAgo: '分钟前',
      hoursAgo: '小时前',
      daysAgo: '天前',
    },
    EnUs: {
      filterAll: 'All Providers',
      rangeToday: 'Today',
      range7d: 'Last 7d',
      range30d: 'Last 30d',
      btnRefresh: 'Refresh',
      exportJson: 'Export JSON',
      exportCsv: 'Export CSV',
      btnSettings: 'Settings',
      kpiTotal: 'Total Tokens',
      kpiCache: 'Dual Cache Hit Rate',
      kpiCost: 'API-Equivalent Est.',
      kpiReqs: 'Requests & Coverage',
      latestTurn: 'Latest Turn',
      cumulative: 'Cumulative',
      pricedCoverage: 'Priced coverage',
      trendTitle: 'Daily Token Trend',
      heatmapTitle: '30-Day Activity Heatmap',
      less: 'Less',
      more: 'More',
      seriesCache: 'Cache Read',
      seriesInput: 'Uncached In',
      seriesOutput: 'Output',
      quotasTitle: 'Quotas & Credits Status',
      awaitingReset: 'Reset time reached — awaiting new activity',
      planRestrictedPrefix: 'Plan restricted: ',
      noData: 'No Data',
      creditsLabel: 'Credits / Plan',
      quota5h: '5h Window',
      quota7d: '7d Weekly',
      tableTitle: 'Model Distribution',
      colModel: 'Model',
      colProvider: 'Provider',
      colReqs: 'Reqs',
      colInput: 'Uncached In',
      colCache: 'Cache Read',
      colOutput: 'Output (Reas.)',
      colCacheRate: 'Cache Hit',
      colCost: 'API Est.',
      unpricedLabel: 'Unpriced',
      coverageComplete: 'Complete',
      coveragePartial: 'Partial',
      coverageUnknown: 'Pending',
      emptyModels: 'No records in the selected window.',
      settingsTitle: 'Preferences',
      themeLabel: 'Theme',
      themeDark: 'Obsidian',
      themeLight: 'Porcelain',
      langLabel: 'Language',
      placementLabel: 'Display Mode',
      placeTaskbar: 'Taskbar',
      placeDesktop: 'Desktop',
      placeFloating: 'Floating',
      taskbarPosLabel: 'Taskbar Position',
      taskbarLeft: 'Left',
      taskbarRight: 'Right',
      opacityLabel: 'Opacity',
      cfgCodexEnabled: 'Track Codex',
      cfgAgEnabled: 'Track Antigravity',
      cfgAlwaysOnTop: 'Always on top (floating)',
      cfgClickThrough: 'Click-through (floating)',
      cfgStartOnLogin: 'Start on Windows login',
      cfgLowThreshold: 'Low-quota alert threshold',
      remaining: 'left',
      used: 'used',
      resetsIn: 'Resets in',
      observedAt: 'Observed',
      updatedPrefix: 'Updated ',
      devicesTitle: 'Devices & Sync Status',
      allDevices: 'All Devices',
      btnSyncNow: 'Sync Now',
      colDevice: 'Device',
      colSyncStatus: 'Status',
      colLastSync: 'Last Synced',
      colTodayTokens: 'Today Tokens',
      colRangeTokens: 'Selected Range',
      deviceLocalBadge: 'This PC',
      statusLocal: 'Local',
      statusSynced: 'Synced',
      statusStale: 'Stale',
      statusError: 'Error',
      syncModeLocal: 'Local Only',
      syncModeFolder: 'Folder Sync',
      syncDevicesCount: 'devices',
      syncPublishedPrefix: 'Published ',
      syncSetupHint: 'Select a Nutstore / cloud sync folder to merge usage and Codex quota progress across PCs.',
      btnConfigureSync: 'Configure Sync',
      syncSectionTitle: 'Nutstore / Local Folder Sync',
      cfgSyncEnabled: 'Enable multi-device folder sync',
      cfgSyncDir: 'Sync folder',
      btnPickFolder: 'Choose Folder...',
      syncDirUnset: 'Not set (choose a Nutstore sync folder)',
      cfgDeviceName: 'This device name',
      cfgGroupId: 'Sync group ID',
      cfgGroupIdHint: 'Use the same ID on all PCs to pair (ASCII letters, digits, -, _)',
      cfgSyncCredits: 'Sync Credits balance & plan',
      syncPrivacyNote: 'Aggregates & quotas only — no prompts or logs',
      updateSectionTitle: 'Auto Update & Repository',
      cfgRefreshPricing: 'Refresh model prices online on startup',
      cfgAutoUpdate: 'Check & update automatically on startup',
      btnCheckUpdate: 'Check Updates',
      btnCheckingUpdate: 'Checking...',
      btnApplyUpdate: 'Update & Restart',
      btnOpenRepo: 'GitHub Repo',
      updateChecking: 'Checking GitHub for the latest stable release...',
      updateUpToDate: 'Already up to date',
      updateAvailablePrefix: 'Update available:',
      updateCurrentLabel: 'current',
      updateDownloading: 'Downloading & verifying package',
      updateRestarting: 'Verified — restarting to apply update...',
      updateFailedPrefix: 'Update failed: ',
      filterDevicePrefix: 'Device: ',
      justNow: 'Just now',
      minsAgo: 'm ago',
      hoursAgo: 'h ago',
      daysAgo: 'd ago',
    },
  };

  const uiState = {
    provider: 'all',
    range: 'today',
    deviceId: null,
    config: {
      theme: 'Dark',
      language: 'ZhCn',
      display_placement: 'Taskbar',
      taskbar_position: 'Right',
      overlay_opacity_pct: 90,
      always_on_top: true,
      click_through: false,
      start_on_login: false,
      auto_update: false,
      refresh_pricing_on_startup: false,
      low_quota_threshold_pct: 10,
      cooldown_minutes: 60,
      codex: { enabled: true },
      antigravity: { enabled: true, poll_interval_secs: 90 },
      folder_sync: {
        enabled: false,
        sync_dir: null,
        device_name: '',
        group_id: 'default',
        sync_credits: true,
      },
    },
    updateStatus: {
      state: 'idle',
      current_version: '1.2.1',
      latest_tag: null,
      error: null,
    },
    snapshot: null,
  };

  function t(key) {
    const lang = uiState.config.language === 'EnUs' ? 'EnUs' : 'ZhCn';
    return I18N[lang][key] ?? key;
  }

  function postToHost(command, payload = null) {
    if (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function') {
      window.chrome.webview.postMessage({
        protocol_version: PROTOCOL_VERSION,
        command,
        payload,
      });
    }
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function svgEl(tag, attrs = {}) {
    const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, String(v));
    return node;
  }

  function fmtTokens(n) {
    if (n == null || !Number.isFinite(n)) return '—';
    if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
    if (n >= 1e6) return `${(n / 1e6).toFixed(2)}M`;
    if (n >= 1e3) return `${(n / 1e3).toFixed(1)}K`;
    return String(n);
  }

  function fmtPct(ratio) {
    if (ratio == null || !Number.isFinite(ratio)) return '—';
    return `${(ratio * 100).toFixed(1)}%`;
  }

  function fmtDurationMs(ms) {
    if (ms == null || ms <= 0) return uiState.config.language === 'EnUs' ? '0m' : '0分钟';
    const zh = uiState.config.language !== 'EnUs';
    if (ms > 86_400_000) {
      const totalHours = Math.ceil(ms / 3_600_000);
      const days = Math.floor(totalHours / 24);
      const hours = totalHours % 24;
      if (zh) return hours > 0 ? `${days}天${hours}时` : `${days}天`;
      return hours > 0 ? `${days}d ${hours}h` : `${days}d`;
    }
    const totalMin = Math.ceil(ms / 60_000);
    if (totalMin >= 1440) return zh ? '1天' : '1d';
    const hours = Math.floor(totalMin / 60);
    const mins = totalMin % 60;
    if (hours > 0) {
      if (zh) return mins > 0 ? `${hours}时${mins}分` : `${hours}小时`;
      return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`;
    }
    return zh ? `${totalMin}分钟` : `${totalMin}m`;
  }

  function fmtResetTarget(resetsInMs, updatedAtMs) {
    if (resetsInMs == null || resetsInMs <= 0) return '';
    const dur = fmtDurationMs(resetsInMs);
    const base = updatedAtMs || Date.now();
    const target = new Date(base + resetsInMs);
    const now = new Date(base);
    const hh = String(target.getHours()).padStart(2, '0');
    const mm = String(target.getMinutes()).padStart(2, '0');
    const sameDay = target.getFullYear() === now.getFullYear()
      && target.getMonth() === now.getMonth()
      && target.getDate() === now.getDate();
    const clock = sameDay
      ? `${hh}:${mm}`
      : `${String(target.getMonth() + 1).padStart(2, '0')}/${String(target.getDate()).padStart(2, '0')} ${hh}:${mm}`;
    return uiState.config.language === 'EnUs'
      ? `${t('resetsIn')} ${dur} (${clock})`
      : `${dur}后重置 (${clock})`;
  }

  function isProPlan(planType) {
    if (!planType || typeof planType !== 'string') return false;
    return planType.trim().toLowerCase().startsWith('pro');
  }

  function periodLabel(q) {
    if (q.period_kind === 'FiveHour') return t('quota5h');
    if (q.period_kind === 'Weekly') return t('quota7d');
    return String(q.target_label || '');
  }

  function fmtTime(ms) {
    if (!ms) return '—';
    const d = new Date(ms);
    return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  }

  function fmtDateTimeLocal(ms) {
    if (!ms) return '—';
    const d = new Date(ms);
    const now = new Date();
    const hh = String(d.getHours()).padStart(2, '0');
    const mm = String(d.getMinutes()).padStart(2, '0');
    const sameDay = d.getFullYear() === now.getFullYear()
      && d.getMonth() === now.getMonth()
      && d.getDate() === now.getDate();
    if (sameDay) return `${hh}:${mm}`;
    return `${String(d.getMonth() + 1).padStart(2, '0')}/${String(d.getDate()).padStart(2, '0')} ${hh}:${mm}`;
  }

  function fmtRelativeTime(ms, nowMs) {
    if (!ms) return '—';
    const diff = Math.max(0, (nowMs || Date.now()) - ms);
    const mins = Math.floor(diff / 60_000);
    if (mins < 1) return t('justNow');
    if (mins < 60) return uiState.config.language === 'EnUs' ? `${mins}${t('minsAgo')}` : `${mins} ${t('minsAgo')}`;
    const hours = Math.floor(mins / 60);
    if (hours < 24) return uiState.config.language === 'EnUs' ? `${hours}${t('hoursAgo')}` : `${hours} ${t('hoursAgo')}`;
    const days = Math.floor(hours / 24);
    return uiState.config.language === 'EnUs' ? `${days}${t('daysAgo')}` : `${days} ${t('daysAgo')}`;
  }

  function fmtDateUtc(ms) {
    const d = new Date(ms);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  }

  function showTip(evt, text) {
    const tip = document.getElementById('floating-tip');
    tip.textContent = text;
    tip.style.left = `${Math.min(window.innerWidth - 260, evt.clientX + 12)}px`;
    tip.style.top = `${Math.max(12, evt.clientY - 36)}px`;
    tip.classList.add('visible');
  }

  function hideTip() {
    document.getElementById('floating-tip').classList.remove('visible');
  }

  function showToast(msg) {
    const node = document.getElementById('status-toast');
    node.textContent = msg;
    setTimeout(() => {
      if (node.textContent === msg) node.textContent = '';
    }, 3000);
  }

  function quotaColor(usedPct) {
    const rem = 100 - usedPct;
    if (rem <= 10) return 'var(--danger)';
    if (rem <= 25) return 'var(--warn)';
    return 'var(--ok)';
  }

  function formatCreditState(state) {
    if (state === 'Unknown') return t('noData');
    if (state === 'None') return uiState.config.language === 'EnUs' ? 'None' : '无';
    if (state === 'Unlimited') return uiState.config.language === 'EnUs' ? 'Unlimited' : '无限额';
    if (state && typeof state === 'object' && 'Limited' in state) {
      const bal = state.Limited?.balance_text;
      return bal ? `$${bal}` : t('noData');
    }
    return t('noData');
  }

  function renderHeatmapAndTrend(cells) {
    const grid = document.getElementById('heatmap-grid');
    grid.replaceChildren();
    const list = Array.isArray(cells) ? cells.slice(-30) : [];
    for (const c of list) {
      const lv = Math.max(0, Math.min(4, Number(c.level || 0)));
      const box = el('div', `hm-cell hm-lv-${lv}`);
      const tip = `${fmtDateUtc(c.date_utc_start_ms)} | ${fmtTokens(c.total_tokens)} tokens · ${c.request_count} reqs (Lv.${lv})`;
      box.addEventListener('mousemove', e => showTip(e, tip));
      box.addEventListener('mouseleave', hideTip);
      grid.appendChild(box);
    }

    // Trend chart uses last 7 days from heatmap cells
    const host = document.getElementById('trend-chart');
    host.replaceChildren();
    const recent = list.slice(-7);
    const W = 540;
    const H = 184;
    const pad = { top: 14, right: 12, bottom: 26, left: 48 };
    const plotW = W - pad.left - pad.right;
    const plotH = H - pad.top - pad.bottom;
    const maxVal = Math.max(1, ...recent.map(d => d.total_tokens || 0)) * 1.15;
    const svg = svgEl('svg', { viewBox: `0 0 ${W} ${H}`, width: '100%', height: '100%' });

    for (let i = 0; i <= 3; i++) {
      const y = pad.top + (plotH * i) / 3;
      const val = maxVal * (1 - i / 3);
      svg.appendChild(svgEl('line', {
        x1: pad.left, x2: W - pad.right, y1: y, y2: y,
        stroke: 'var(--border-subtle)', 'stroke-dasharray': i === 3 ? '' : '3 3',
      }));
      const lbl = svgEl('text', {
        x: pad.left - 8, y: y + 4, 'text-anchor': 'end',
        fill: 'var(--text-muted)', 'font-size': 10.5, 'font-family': 'var(--font-mono)',
      });
      lbl.textContent = fmtTokens(Math.round(val));
      svg.appendChild(lbl);
    }

    if (recent.length > 0) {
      const slotW = plotW / recent.length;
      const barW = Math.min(34, slotW * 0.56);
      recent.forEach((d, i) => {
        const x = pad.left + i * slotW + (slotW - barW) / 2;
        const h = ((d.total_tokens || 0) / maxVal) * plotH;
        if (h > 0) {
          svg.appendChild(svgEl('rect', {
            x, y: pad.top + plotH - h, width: barW, height: Math.max(2, h),
            rx: 3, fill: 'var(--series-cache)',
          }));
        }
        const hit = svgEl('rect', {
          x: pad.left + i * slotW, y: pad.top, width: slotW, height: plotH,
          fill: 'transparent',
        });
        const label = fmtDateUtc(d.date_utc_start_ms).slice(5);
        hit.addEventListener('mousemove', e => showTip(e, `${label} | ${fmtTokens(d.total_tokens)} tokens · ${d.request_count} reqs`));
        hit.addEventListener('mouseleave', hideTip);
        svg.appendChild(hit);

        const xl = svgEl('text', {
          x: pad.left + i * slotW + slotW / 2, y: H - 7, 'text-anchor': 'middle',
          fill: 'var(--text-muted)', 'font-size': 10.5, 'font-family': 'var(--font-mono)',
        });
        xl.textContent = label;
        svg.appendChild(xl);
      });
    }
    host.appendChild(svg);
  }

  function renderQuotas(providers) {
    const stack = document.getElementById('detail-quota-stack');
    stack.replaceChildren();
    let renderedAny = false;

    for (const p of providers || []) {
      const pName = p.provider === 'codex' ? 'Codex' : 'Antigravity';
      const pClass = p.provider === 'codex' ? 'badge badge-codex' : 'badge badge-ag';
      const hide5h = p.provider === 'codex' && isProPlan(p.credits?.plan_type);

      for (const q of p.quotas || []) {
        if (hide5h && q.period_kind === 'FiveHour') continue;
        renderedAny = true;
        const item = el('div', 'quota-item');
        const top = el('div', 'ov-row');
        const left = el('div', 'ov-label');
        left.append(el('span', pClass, pName), el('span', '', periodLabel(q)));
        const right = el('span', 'ov-val tnum');
        const track = el('div', 'progress-track');
        const fill = el('div', 'progress-fill');
        const meta = el('div', 'quota-meta tnum');

        const st = q.state;
        if (st && typeof st === 'object' && 'Active' in st) {
          const used = Number(st.Active.used_pct || 0);
          const rem = Math.max(0, Math.min(100, Number(st.Active.remaining_pct ?? (100 - used))));
          right.textContent = `${rem.toFixed(0)}% ${t('remaining')}`;
          right.style.color = quotaColor(used);
          fill.style.width = `${rem}%`;
          fill.style.background = quotaColor(used);
          const resetTxt = fmtResetTarget(st.Active.resets_in_ms, uiState.snapshot?.updated_at_ms);
          const srcSuffix = q.source_device_name ? ` · ${q.source_device_name}` : '';
          meta.append(
            el('span', '', `${t('used')} ${used.toFixed(0)}%${resetTxt ? ` · ${resetTxt}` : ''}`),
            el('span', '', `${t('observedAt')} ${fmtTime(q.observed_at_ms)}${srcSuffix}`),
          );
        } else if (st && typeof st === 'object' && 'AwaitingNewActivity' in st) {
          right.textContent = uiState.config.language === 'EnUs' ? 'Awaiting' : '等待新活动';
          right.style.color = 'var(--warn)';
          const lastUsed = st.AwaitingNewActivity.last_used_pct;
          if (typeof lastUsed === 'number') {
            fill.style.width = `${Math.max(0, 100 - lastUsed)}%`;
            fill.style.background = 'var(--warn)';
            fill.style.opacity = '0.45';
          }
          meta.append(el('span', '', t('awaitingReset')));
        } else if (st && typeof st === 'object' && 'PlanRestricted' in st) {
          right.textContent = uiState.config.language === 'EnUs' ? 'Restricted' : '套餐受限';
          right.style.color = 'var(--text-secondary)';
          meta.append(el('span', '', `${t('planRestrictedPrefix')}${st.PlanRestricted.reason || ''}`));
        } else {
          right.textContent = t('noData');
          right.style.color = 'var(--text-muted)';
          meta.append(el('span', '', t('noData')));
        }

        top.append(left, right);
        track.appendChild(fill);
        item.append(top, track, meta);
        stack.appendChild(item);
      }

      if (p.credits) {
        renderedAny = true;
        const cred = el('div', 'quota-item');
        const cTop = el('div', 'ov-row');
        cTop.append(el('span', 'ov-label', `${pName} · ${t('creditsLabel')}`), el('span', 'ov-val mono', formatCreditState(p.credits.state)));
        const cMeta = el('div', 'quota-meta');
        const planParts = [];
        if (p.credits.plan_type) planParts.push(`plan: ${p.credits.plan_type}`);
        if (p.credits.service_tier) planParts.push(`tier: ${p.credits.service_tier}`);
        cMeta.append(el('span', 'mono', planParts.join(' · ') || t('noData')));
        cred.append(cTop, cMeta);
        stack.appendChild(cred);
      }
    }

    if (!renderedAny) {
      stack.appendChild(el('div', 'empty-state', t('noData')));
    }
  }

  function postFilter() {
    postToHost('filter', {
      provider: uiState.provider,
      range: uiState.range,
      device_id: uiState.deviceId,
    });
  }

  function renderDevices(snap) {
    const syncCfg = uiState.config.folder_sync || {};
    const syncEnabled = Boolean(syncCfg.enabled && syncCfg.sync_dir);
    const devices = Array.isArray(snap.devices) ? snap.devices : [];
    const pill = document.getElementById('sync-status-badge');

    if (syncEnabled) {
      if (snap.sync_error) {
        pill.className = 'badge badge-warn sync-pill';
        pill.textContent = `${t('statusError')} · ${devices.length} ${t('syncDevicesCount')}`;
        pill.title = snap.sync_error;
      } else {
        pill.className = 'badge badge-ok sync-pill';
        pill.textContent = `${t('syncModeFolder')} · ${devices.length} ${t('syncDevicesCount')}`;
        pill.title = syncCfg.sync_dir || '';
      }
    } else {
      pill.className = 'badge badge-neutral sync-pill';
      pill.textContent = t('syncModeLocal');
      pill.title = '';
    }

    const errBanner = document.getElementById('sync-error-banner');
    if (syncEnabled && snap.sync_error) {
      errBanner.textContent = snap.sync_error;
      errBanner.classList.remove('hidden');
    } else {
      errBanner.textContent = '';
      errBanner.classList.add('hidden');
    }

    const setupHint = document.getElementById('sync-setup-hint');
    setupHint.classList.toggle('hidden', syncEnabled);

    const btnSyncNow = document.getElementById('btn-sync-now');
    btnSyncNow.classList.toggle('hidden', !syncEnabled);

    const pubNode = document.getElementById('sync-published-at');
    if (syncEnabled && snap.sync_last_published_at_ms) {
      pubNode.textContent = `${t('syncPublishedPrefix')}${fmtDateTimeLocal(snap.sync_last_published_at_ms)}`;
    } else {
      pubNode.textContent = '';
    }

    const selectedId = uiState.deviceId;
    const chip = document.getElementById('device-filter-chip');
    const btnAll = document.getElementById('btn-device-all');
    if (selectedId) {
      const matched = devices.find(d => d.device_id === selectedId || (selectedId === 'local' && d.is_local));
      chip.textContent = `${t('filterDevicePrefix')}${matched ? matched.device_name : selectedId}`;
      chip.classList.remove('hidden');
      btnAll.classList.remove('hidden');
    } else {
      chip.classList.add('hidden');
      btnAll.classList.add('hidden');
    }

    const tbody = document.getElementById('device-tbody');
    tbody.replaceChildren();
    const totalRangeTokens = devices.reduce((sum, d) => sum + Number(d.selected_range_tokens || 0), 0);

    for (const dev of devices) {
      const tr = el('tr');
      const isSelected = selectedId != null && (selectedId === dev.device_id || (selectedId === 'local' && dev.is_local));
      if (isSelected) tr.classList.add('device-row-active');

      tr.addEventListener('click', () => {
        if (isSelected) {
          uiState.deviceId = null;
        } else {
          uiState.deviceId = dev.is_local ? 'local' : dev.device_id;
        }
        postFilter();
        render();
      });

      const tdName = el('td');
      const nameWrap = el('div', 'device-name-cell');
      nameWrap.appendChild(el('span', '', dev.device_name || dev.device_id));
      if (dev.is_local) {
        nameWrap.appendChild(el('span', 'badge badge-codex', t('deviceLocalBadge')));
      }
      tdName.appendChild(nameWrap);

      const tdStatus = el('td');
      let statusCls = 'badge badge-neutral';
      let statusTxt = t('statusLocal');
      if (dev.status === 'Local') {
        statusCls = 'badge badge-codex';
        statusTxt = t('statusLocal');
      } else if (dev.status === 'Synced') {
        statusCls = 'badge badge-ok';
        statusTxt = t('statusSynced');
      } else if (dev.status === 'Stale') {
        statusCls = 'badge badge-warn';
        statusTxt = t('statusStale');
      } else if (dev.status === 'Error') {
        statusCls = 'badge badge-danger';
        statusTxt = t('statusError');
      }
      tdStatus.appendChild(el('span', statusCls, statusTxt));

      const tdSyncTime = el('td', 'tnum');
      const timeWrap = el('div', 'sync-time-cell');
      timeWrap.append(
        el('span', 'sync-time-rel', fmtRelativeTime(dev.last_synced_at_ms, snap.updated_at_ms)),
        el('span', 'sync-time-abs mono', fmtDateTimeLocal(dev.last_synced_at_ms)),
      );
      tdSyncTime.appendChild(timeWrap);

      const tdToday = el('td', 'num tnum', fmtTokens(dev.today_tokens));

      const share = totalRangeTokens > 0 ? (Number(dev.selected_range_tokens || 0) / totalRangeTokens) : 0;
      const tdRange = el('td', 'num tnum');
      const meter = el('div', 'mini-meter');
      const bar = el('div', 'mini-meter-bar');
      const fill = el('div', 'mini-meter-fill');
      fill.style.width = `${Math.round(share * 100)}%`;
      fill.style.background = dev.is_local ? 'var(--accent-codex)' : 'var(--accent-ag)';
      bar.appendChild(fill);
      meter.append(bar, el('span', '', fmtTokens(dev.selected_range_tokens)));
      tdRange.appendChild(meter);

      const tdReqs = el('td', 'num tnum', Number(dev.selected_range_requests || 0).toLocaleString());
      const tdCost = el('td', 'num tnum', dev.selected_range_cost_micro_usd > 0
        ? `$${(dev.selected_range_cost_micro_usd / 1_000_000).toFixed(2)}`
        : '—');

      tr.append(tdName, tdStatus, tdSyncTime, tdToday, tdRange, tdReqs, tdCost);
      tbody.appendChild(tr);
    }
  }

  function renderModels(models) {
    const tbody = document.getElementById('model-tbody');
    tbody.replaceChildren();
    const rows = (models || []).filter(m => uiState.provider === 'all' || m.provider === uiState.provider);
    document.getElementById('table-count').textContent = `${rows.length}`;
    if (rows.length === 0) {
      const tr = el('tr');
      const td = el('td', 'empty-state', t('emptyModels'));
      td.colSpan = 8;
      tr.appendChild(td);
      tbody.appendChild(tr);
      return;
    }
    for (const row of rows) {
      const m = row.metrics;
      const tr = el('tr');
      const tdModel = el('td', 'model-cell', String(row.display_model || 'Unknown'));
      const tdProv = el('td');
      tdProv.appendChild(el('span', row.provider === 'codex' ? 'badge badge-codex' : 'badge badge-ag', row.provider === 'codex' ? 'Codex' : 'Antigravity'));

      const totalIn = (m.non_cached_input_tokens || 0) + (m.cache_read_tokens || 0);
      const hit = totalIn > 0 ? m.cache_read_tokens / totalIn : null;
      const tdHit = el('td', 'num tnum');
      const meter = el('div', 'mini-meter');
      const bar = el('div', 'mini-meter-bar');
      const fill = el('div', 'mini-meter-fill');
      fill.style.width = `${hit != null ? Math.round(hit * 100) : 0}%`;
      if (hit != null && hit < 0.35) fill.style.background = 'var(--warn)';
      bar.appendChild(fill);
      meter.append(bar, el('span', '', fmtPct(hit)));
      tdHit.appendChild(meter);

      const tdCost = el('td', 'num tnum');
      if (m.priced_request_count > 0) {
        tdCost.textContent = `$${(m.cost_micro_usd / 1_000_000).toFixed(2)}`;
      } else {
        tdCost.appendChild(el('span', 'badge badge-neutral', t('unpricedLabel')));
      }

      const outTxt = m.reasoning_output_tokens > 0
        ? `${fmtTokens(m.output_tokens)} (${fmtTokens(m.reasoning_output_tokens)})`
        : fmtTokens(m.output_tokens);

      tr.append(
        tdModel,
        tdProv,
        el('td', 'num tnum', String(m.request_count)),
        el('td', 'num tnum', fmtTokens(m.non_cached_input_tokens)),
        el('td', 'num tnum', fmtTokens(m.cache_read_tokens)),
        el('td', 'num tnum', outTxt),
        tdHit,
        tdCost,
      );
      tbody.appendChild(tr);
    }
  }

  const byId = id => document.getElementById(id);
  const noteText = (zh,en) => uiState.config.language === 'EnUs' ? en : zh;
  const statuses = {Active:'进行中', Review:'待验证', Blocked:'阻塞', Paused:'暂停', Done:'已收尾'};
  let notesState = null;
  let editing = null;
  let draftRevision = null;
  let pendingDelete = null;
  let pendingSave = false;
  let notesLanguage = null;

  function translateNotes() {
    if (notesLanguage === uiState.config.language) return;
    notesLanguage = uiState.config.language;
    document.querySelectorAll('[data-note-zh]').forEach(n => {n.textContent = noteText(n.dataset.noteZh,n.dataset.noteEn);});
    if (notesState) drawNoteList();
  }
  function switchNotes(open) {
    byId('notes-panel').classList.toggle('hidden', !open);
    byId('overview-panel').classList.toggle('hidden', open);
    document.querySelector('.win-right').classList.toggle('hidden',open);
    byId('view-notes').setAttribute('aria-pressed',String(open));
    byId('view-overview').setAttribute('aria-pressed',String(!open));
    if (open) postToHost('projects_get');
  }
  function addStep(value) {
    const row = el('div','note-step');
    const input = el('input');
    input.required = true;
    input.value = value;
    input.setAttribute('aria-label',noteText('下一步','Next step'));
    const remove = el('button','action-btn','−');
    remove.type = 'button';
    remove.setAttribute('aria-label',noteText('移除此步','Remove step'));
    remove.onclick = () => { if (row.parentNode.children.length > 1) {row.remove();byId('note-add-step').disabled=false;} };
    row.append(input,remove);
    byId('note-steps').append(row);
    byId('note-add-step').disabled = byId('note-steps').children.length >= 3;
  }
  function editNote(project) {
    if (!notesState) return;
    pendingSave = false;
    editing = project?.id ?? null;
    draftRevision = notesState.revision;
    byId('note-name').value = project?.name ?? '';
    byId('note-status').value = project?.status ?? 'Active';
    byId('note-progress').value = project?.progress ?? '';
    byId('note-current').value = project?.current_summary ?? '';
    byId('note-remark').value = project?.note ?? '';
    byId('note-steps').replaceChildren();
    (project?.next_steps ?? ['']).forEach(addStep);
    byId('note-fields').disabled = Boolean(notesState.store_error);
  }
  function drawNoteList() {
    const s = notesState;
    const locked = Boolean(s.store_error);
    const list = byId('notes-list');
    list.replaceChildren();
    byId('notes-visible').checked = s.sticky_visible;
    byId('notes-visible').disabled = false;
    byId('notes-warning').hidden = !locked;
    byId('notes-warning').textContent = locked ? noteText('项目库只读 · ','Read-only project store · ') + s.store_error : '';
    ['notes-new','notes-import','note-paste','note-submit-text'].forEach(id=>{byId(id).disabled=locked;});
    if (locked) byId('note-fields').disabled=true;
    s.projects.forEach((p,i) => {
      const card = el('article','card note-list-item');
      card.classList.toggle('active',p.id===s.active_id);
      card.onclick = e => {
        if (!locked && !e.target.closest('button')) postToHost('projects_set_active',{id:p.id});
      };
      const heading = el('button','note-heading',p.name);
      heading.disabled = locked;
      heading.onclick = () => postToHost('projects_set_active',{id:p.id});
      const badgeClasses = {Active:'badge-ok',Review:'badge-warn',Blocked:'badge-danger',Paused:'badge-neutral',Done:'badge-ok'};
      const badge = el('span','badge '+badgeClasses[p.status],noteText(statuses[p.status],p.status));
      const meta = el('div','notes-tools');
      meta.append(badge);
      if (p.progress != null) meta.append(el('span','mono',String(p.progress)+'%'));
      meta.append(el('time','muted-xs',new Date(p.updated_at*1000).toLocaleString()));
      const actions = el('div','note-actions');
      function action(label,fn,disabled=false) {
        const button=el('button','action-btn',label);
        button.disabled=locked||disabled;
        button.onclick=fn;
        actions.append(button);
      }
      const move = delta => {
        const ids=s.projects.map(v=>v.id);
        [ids[i],ids[i+delta]]=[ids[i+delta],ids[i]];
        postToHost('projects_reorder',{ordered_ids:ids,revision:s.revision});
      };
      action('↑',()=>move(-1),i===0);
      action('↓',()=>move(1),i===s.projects.length-1);
      action(noteText('编辑','Edit'),()=>editNote(p));
      action(noteText('删除','Delete'),()=>{
        pendingDelete={id:p.id,revision:s.revision};
        byId('note-delete-title').textContent=noteText('确认删除项目 ','Delete project ')+p.name+'?';
        byId('note-delete-dialog').showModal();
      });
      card.append(heading,meta,el('div','',p.current_summary),actions);
      list.append(card);
    });
  }
  function receiveNotes(state) {
    notesState=state;
    drawNoteList();
    if (draftRevision===null) editNote(state.projects.find(p=>p.id===state.active_id));
  }
  function bindNotes() {
    ['notes-new','notes-import','notes-visible'].forEach(id => {byId(id).disabled=true;});
    byId('view-notes').onclick=()=>switchNotes(true);
    byId('view-overview').onclick=()=>switchNotes(false);
    byId('notes-new').onclick=()=>editNote(null);
    byId('note-add-step').onclick=()=>{if(byId('note-steps').children.length<3)addStep('');};
    byId('note-reload').onclick=()=>editNote(notesState.projects.find(p=>p.id===editing));
    byId('notes-visible').onchange=e=>postToHost('sticky_note_toggle',{visible:e.target.checked});
    byId('note-form').onsubmit=e=>{
      e.preventDefault();
      if (pendingSave) return;
      const value=id=>byId(id).value.trim();
      const input={name:value('note-name'),status:value('note-status'),progress:value('note-progress')===''?null:Number(value('note-progress')),
        current_summary:value('note-current'),next_steps:Array.from(byId('note-steps').querySelectorAll('input'),n=>n.value.trim()),note:value('note-remark')||null};
      if(!input.name || [...input.name].length>80 || [...input.current_summary].length>400 || [...(input.note||'')].length>160 ||
          input.next_steps.some(step=>!step || [...step].length>160)) {
        byId('notes-message').textContent=noteText('请核对字段长度和非空步骤。','Check field lengths and enter a nonempty next step.');
        return;
      }
      pendingSave=true;
      postToHost('project_save',{id:editing,input,revision:draftRevision});
    };
    byId('note-delete-ok').onclick=()=>{postToHost('project_delete',pendingDelete);byId('note-delete-dialog').close();};
    byId('note-delete-cancel').onclick=()=>byId('note-delete-dialog').close();
    const dialog=byId('note-import-dialog');
    byId('notes-import').onclick=()=>dialog.showModal();
    byId('note-import-close').onclick=()=>dialog.close();
    byId('note-copy').onclick=()=>postToHost('projects_copy_template');
    byId('note-paste').onclick=()=>postToHost('projects_import_clipboard');
    byId('note-submit-text').onclick=()=>{
      const payload={text:byId('note-source').value};
      const wire=JSON.stringify({protocol_version:PROTOCOL_VERSION,command:'projects_import_text',payload});
      if(new TextEncoder().encode(wire).length>16384) {
        byId('import-message').textContent=noteText('文本超限，请从剪贴板一键导入。','Use Import from clipboard for longer text.');
        return;
      }
      postToHost('projects_import_text',payload);
    };
    switchNotes(false);
  }
  function render() {
    translateNotes();
    document.documentElement.setAttribute('data-theme', uiState.config.theme === 'Light' ? 'light' : 'dark');
    document.querySelectorAll('[data-i18n]').forEach(n => { n.textContent = t(n.getAttribute('data-i18n')); });

    document.querySelectorAll('[data-filter]').forEach(b => b.classList.toggle('active', b.getAttribute('data-filter') === uiState.provider));
    document.querySelectorAll('[data-range]').forEach(b => b.classList.toggle('active', b.getAttribute('data-range') === uiState.range));
    document.querySelectorAll('[data-cfg-theme]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-theme') === uiState.config.theme));
    document.querySelectorAll('[data-cfg-lang]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-lang') === uiState.config.language));
    document.querySelectorAll('[data-cfg-placement]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-placement') === (uiState.config.display_placement || 'Taskbar')));
    document.querySelectorAll('[data-cfg-taskbar-pos]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-taskbar-pos') === (uiState.config.taskbar_position || 'Right')));

    document.getElementById('cfg-opacity').value = String(uiState.config.overlay_opacity_pct);
    document.getElementById('cfg-opacity-val').textContent = `${uiState.config.overlay_opacity_pct}%`;
    document.getElementById('cfg-codex-enabled').checked = Boolean(uiState.config.codex?.enabled);
    document.getElementById('cfg-ag-enabled').checked = Boolean(uiState.config.antigravity?.enabled);
    document.getElementById('cfg-topmost').checked = Boolean(uiState.config.always_on_top);
    document.getElementById('cfg-clickthrough').checked = Boolean(uiState.config.click_through);
    document.getElementById('cfg-autostart').checked = Boolean(uiState.config.start_on_login);
    document.getElementById('cfg-threshold').value = String(uiState.config.low_quota_threshold_pct);
    document.getElementById('cfg-threshold-val').textContent = `${uiState.config.low_quota_threshold_pct}%`;

    const fsCfg = uiState.config.folder_sync || {};
    document.getElementById('cfg-sync-enabled').checked = Boolean(fsCfg.enabled);
    document.getElementById('cfg-sync-enabled').disabled = !fsCfg.sync_dir;
    document.getElementById('cfg-sync-dir-val').textContent = fsCfg.sync_dir || t('syncDirUnset');
    const devInput = document.getElementById('cfg-sync-device-name');
    if (document.activeElement !== devInput) {
      devInput.value = fsCfg.device_name || '';
    }
    const grpInput = document.getElementById('cfg-sync-group-id');
    if (document.activeElement !== grpInput) {
      grpInput.value = fsCfg.group_id || 'default';
    }
    document.getElementById('cfg-sync-credits').checked = fsCfg.sync_credits !== false;
    document.getElementById('btn-sync-now-drawer').disabled = !(fsCfg.enabled && fsCfg.sync_dir);
    document.getElementById('cfg-refresh-pricing').checked = uiState.config.refresh_pricing_on_startup === true;
    document.getElementById('cfg-auto-update').checked = uiState.config.auto_update === true;
    renderUpdateStatus();

    const snap = uiState.snapshot;
    if (!snap) return;

    const rangeAgg = uiState.range === '7d' ? snap.last_7_days : uiState.range === '30d' ? snap.last_30_days : snap.today;
    const m = rangeAgg.metrics;
    const totalIn = (m.non_cached_input_tokens || 0) + (m.cache_read_tokens || 0);
    const cacheRatio = totalIn > 0 ? m.cache_read_tokens / totalIn : null;

    document.getElementById('kpi-total-val').textContent = fmtTokens(m.total_tokens);
    document.getElementById('kpi-total-sub').textContent = `${t('seriesInput')} ${fmtTokens(m.non_cached_input_tokens)} · ${t('seriesOutput')} ${fmtTokens(m.output_tokens)}`;

    const sBar = document.getElementById('kpi-stack-bar');
    sBar.replaceChildren();
    if (m.total_tokens > 0) {
      for (const [val, color] of [
        [m.cache_read_tokens, 'var(--series-cache)'],
        [m.non_cached_input_tokens, 'var(--series-input)'],
        [Math.max(0, m.output_tokens - m.reasoning_output_tokens), 'var(--series-output)'],
        [m.reasoning_output_tokens, 'var(--series-reason)'],
      ]) {
        if (val <= 0) continue;
        const part = el('div');
        part.style.width = `${(val / m.total_tokens) * 100}%`;
        part.style.background = color;
        sBar.appendChild(part);
      }
    }

    document.getElementById('kpi-cache-val').textContent = fmtPct(cacheRatio);
    const latestNode = document.getElementById('kpi-latest-turn-val');
    latestNode.textContent = fmtPct(snap.latest_turn_cache_hit_ratio);
    latestNode.style.color = snap.latest_turn_cache_hit_ratio == null
      ? 'var(--text-muted)'
      : snap.latest_turn_cache_hit_ratio < 0.35
        ? 'var(--warn)'
        : 'var(--ok)';

    const pricedRatio = m.total_tokens > 0 ? m.priced_tokens / m.total_tokens : null;
    document.getElementById('kpi-cost-val').textContent = m.priced_request_count > 0 ? `$${(m.cost_micro_usd / 1_000_000).toFixed(2)}` : '—';
    document.getElementById('kpi-priced-ratio').textContent = pricedRatio != null ? fmtPct(pricedRatio) : '—';
    document.getElementById('kpi-priced-bar').style.width = `${pricedRatio != null ? Math.round(pricedRatio * 100) : 0}%`;

    document.getElementById('kpi-reqs-val').textContent = Number(m.request_count || 0).toLocaleString();
    const covBadge = document.getElementById('kpi-coverage-badge');
    if (rangeAgg.coverage === 'Complete') {
      covBadge.className = 'badge badge-ok';
      covBadge.textContent = t('coverageComplete');
    } else if (rangeAgg.coverage === 'Partial') {
      covBadge.className = 'badge badge-warn';
      covBadge.textContent = t('coveragePartial');
    } else {
      covBadge.className = 'badge badge-neutral';
      covBadge.textContent = t('coverageUnknown');
    }

    document.getElementById('updated-at').textContent = `${t('updatedPrefix')}${fmtTime(snap.updated_at_ms)}`;
    renderHeatmapAndTrend(snap.daily_heatmap);
    renderQuotas(snap.providers);
    renderDevices(snap);
    renderModels(snap.model_distribution);
  }

  function renderUpdateStatus() {
    const st = uiState.updateStatus || {};
    const curVer = st.current_version ? `v${String(st.current_version).replace(/^v/i, '')}` : 'v1.2.1';
    const verNode = document.getElementById('app-version-label');
    if (verNode) verNode.textContent = `TokenPulse ${curVer}`;

    const btnCheck = document.getElementById('btn-check-update');
    const btnApply = document.getElementById('btn-apply-update');
    const box = document.getElementById('update-status-box');
    const txt = document.getElementById('update-status-text');
    if (!btnCheck || !btnApply || !box || !txt) return;

    const busy = st.state === 'checking' || st.state === 'downloading' || st.state === 'restarting';
    btnCheck.disabled = busy;
    btnCheck.textContent = st.state === 'checking' ? t('btnCheckingUpdate') : t('btnCheckUpdate');

    box.className = 'update-status-box';
    btnApply.classList.add('hidden');
    btnApply.disabled = busy;

    if (!st.state || st.state === 'idle') {
      box.classList.add('hidden');
      txt.textContent = '';
      return;
    }

    if (st.state === 'checking') {
      txt.textContent = t('updateChecking');
    } else if (st.state === 'up_to_date') {
      box.classList.add('update-status-ok');
      txt.textContent = `${t('updateUpToDate')} (${curVer})`;
    } else if (st.state === 'available') {
      box.classList.add('update-status-available');
      const tag = st.latest_tag || '';
      txt.textContent = uiState.config.language === 'EnUs'
        ? `${t('updateAvailablePrefix')} ${tag} (${t('updateCurrentLabel')} ${curVer})`
        : `${t('updateAvailablePrefix')} ${tag}（${t('updateCurrentLabel')} ${curVer}）`;
      btnApply.classList.remove('hidden');
    } else if (st.state === 'downloading') {
      box.classList.add('update-status-available');
      const tag = st.latest_tag ? ` ${st.latest_tag}` : '';
      txt.textContent = `${t('updateDownloading')}${tag}...`;
    } else if (st.state === 'restarting') {
      box.classList.add('update-status-ok');
      txt.textContent = t('updateRestarting');
    } else if (st.state === 'error') {
      box.classList.add('update-status-error');
      txt.textContent = `${t('updateFailedPrefix')}${st.error || ''}`;
    } else {
      box.classList.add('hidden');
    }
  }

  function pushConfigUpdate() {
    postToHost('update_config', uiState.config);
    render();
  }

  function bindUi() {
    document.querySelectorAll('[data-filter]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.provider = btn.getAttribute('data-filter');
        postFilter();
        render();
      });
    });

    document.querySelectorAll('[data-range]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.range = btn.getAttribute('data-range');
        postFilter();
        render();
      });
    });

    document.getElementById('btn-device-all').addEventListener('click', () => {
      uiState.deviceId = null;
      postFilter();
      render();
    });
    document.getElementById('btn-sync-now').addEventListener('click', () => postToHost('sync_now'));
    document.getElementById('btn-sync-now-drawer').addEventListener('click', () => postToHost('sync_now'));
    document.getElementById('btn-pick-sync-dir').addEventListener('click', () => postToHost('pick_sync_folder'));
    document.getElementById('btn-check-update').addEventListener('click', () => postToHost('check_update'));
    document.getElementById('btn-apply-update').addEventListener('click', () => postToHost('apply_update'));
    document.getElementById('btn-open-repo').addEventListener('click', () => postToHost('open_repository'));

    document.getElementById('btn-refresh').addEventListener('click', () => postToHost('refresh'));
    document.getElementById('btn-export-json').addEventListener('click', () => postToHost('export_json'));
    document.getElementById('btn-export-csv').addEventListener('click', () => postToHost('export_csv'));

    const backdrop = document.getElementById('settings-backdrop');
    const openSettings = () => backdrop.classList.remove('hidden');
    document.getElementById('btn-settings').addEventListener('click', openSettings);
    document.getElementById('btn-open-sync-settings').addEventListener('click', openSettings);
    document.getElementById('sync-status-badge').addEventListener('click', openSettings);
    document.getElementById('btn-close-settings').addEventListener('click', () => backdrop.classList.add('hidden'));
    backdrop.addEventListener('click', e => { if (e.target === backdrop) backdrop.classList.add('hidden'); });

    document.querySelectorAll('[data-cfg-theme]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.config.theme = btn.getAttribute('data-cfg-theme');
        pushConfigUpdate();
      });
    });
    document.querySelectorAll('[data-cfg-lang]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.config.language = btn.getAttribute('data-cfg-lang');
        pushConfigUpdate();
      });
    });
    document.querySelectorAll('[data-cfg-placement]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.config.display_placement = btn.getAttribute('data-cfg-placement');
        pushConfigUpdate();
      });
    });
    document.querySelectorAll('[data-cfg-taskbar-pos]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.config.taskbar_position = btn.getAttribute('data-cfg-taskbar-pos');
        pushConfigUpdate();
      });
    });
    document.getElementById('cfg-codex-enabled').addEventListener('change', e => {
      uiState.config.codex = { ...(uiState.config.codex || {}), enabled: e.target.checked };
      pushConfigUpdate();
    });
    document.getElementById('cfg-ag-enabled').addEventListener('change', e => {
      uiState.config.antigravity = { ...(uiState.config.antigravity || { poll_interval_secs: 90 }), enabled: e.target.checked };
      pushConfigUpdate();
    });
    document.getElementById('cfg-opacity').addEventListener('input', e => {
      uiState.config.overlay_opacity_pct = Number(e.target.value);
      pushConfigUpdate();
    });
    document.getElementById('cfg-topmost').addEventListener('change', e => {
      uiState.config.always_on_top = e.target.checked;
      pushConfigUpdate();
    });
    document.getElementById('cfg-clickthrough').addEventListener('change', e => {
      uiState.config.click_through = e.target.checked;
      pushConfigUpdate();
    });
    document.getElementById('cfg-autostart').addEventListener('change', e => {
      uiState.config.start_on_login = e.target.checked;
      pushConfigUpdate();
    });
    document.getElementById('cfg-threshold').addEventListener('input', e => {
      uiState.config.low_quota_threshold_pct = Number(e.target.value);
      pushConfigUpdate();
    });
    document.getElementById('cfg-sync-enabled').addEventListener('change', e => {
      uiState.config.folder_sync = { ...(uiState.config.folder_sync || {}), enabled: e.target.checked };
      pushConfigUpdate();
    });
    document.getElementById('cfg-sync-credits').addEventListener('change', e => {
      uiState.config.folder_sync = { ...(uiState.config.folder_sync || {}), sync_credits: e.target.checked };
      pushConfigUpdate();
    });
    document.getElementById('cfg-refresh-pricing').addEventListener('change', e => {
      uiState.config.refresh_pricing_on_startup = e.target.checked;
      pushConfigUpdate();
    });
    document.getElementById('cfg-auto-update').addEventListener('change', e => {
      uiState.config.auto_update = e.target.checked;
      pushConfigUpdate();
    });
    const commitSyncText = () => {
      const deviceName = document.getElementById('cfg-sync-device-name').value.trim();
      const groupId = document.getElementById('cfg-sync-group-id').value.trim() || 'default';
      const cur = uiState.config.folder_sync || {};
      if (deviceName !== (cur.device_name || '') || groupId !== (cur.group_id || 'default')) {
        uiState.config.folder_sync = { ...cur, device_name: deviceName, group_id: groupId };
        pushConfigUpdate();
      }
    };
    for (const id of ['cfg-sync-device-name', 'cfg-sync-group-id']) {
      const input = document.getElementById(id);
      input.addEventListener('change', commitSyncText);
      input.addEventListener('keydown', e => {
        if (e.key === 'Enter') {
          commitSyncText();
          input.blur();
        }
      });
    }

    if (window.chrome && window.chrome.webview) {
      window.chrome.webview.addEventListener('message', event => {
        const msg = event.data;
        if (!msg || typeof msg !== 'object' || msg.protocol_version !== PROTOCOL_VERSION) return;
        if (msg.type === 'open_projects_tab') return switchNotes(true);
        if (msg.type === 'projects_state') return receiveNotes(msg.state);
        if (msg.type === 'project_op_result') {
          const r=msg.result;
          receiveNotes(r.state);
          const message=r.conflict ? noteText('项目库已更改。草稿已保留，可重新加载当前项目。','Projects changed. Your draft is preserved. Reload the project to continue.') : r.message;
          byId('notes-message').textContent=message;
          byId('import-message').textContent=message;
          if (pendingSave && msg.operation==='save') {
            pendingSave=false;
            if(r.ok) {
              editing=editing??r.state.active_id;
              draftRevision=r.state.revision;
            }
          }
          return;
        }
        if (msg.type === 'snapshot' && msg.snapshot) {
          uiState.snapshot = msg.snapshot;
          uiState.deviceId = msg.snapshot.selected_device_id ?? null;
          if (msg.config) {
            uiState.config = {
              ...uiState.config,
              ...msg.config,
              folder_sync: {
                ...(uiState.config.folder_sync || {}),
                ...(msg.config.folder_sync || {}),
              },
            };
          }
          render();
        } else if (msg.type === 'toast' && typeof msg.message === 'string') {
          showToast(msg.message);
        } else if (msg.type === 'update_status' && msg.status && typeof msg.status === 'object') {
          uiState.updateStatus = { ...uiState.updateStatus, ...msg.status };
          renderUpdateStatus();
        }
      });
    }
  }

  bindUi();
  bindNotes();
  render();
  postToHost('ready');
})();
