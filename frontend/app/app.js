(() => {
  'use strict';

  const PROTOCOL_VERSION = 1;

  const I18N = {
    ZhCn: {
      filterAll: '全部平台',
      pageOverview: '用量总览',
      pageCalendar: '活跃月历',
      rangeToday: '今日',
      range7d: '近 7 天',
      range30d: '近 30 天',
      days7: '7天',
      days14: '14天',
      days30: '30天',
      calToday: '本月',
      calSummaryTitle: '月度概览',
      calActiveDays: '活跃天数',
      calDailyAvg: '日均消耗',
      calPeakDay: '单日峰值',
      calNoUsage: '当日暂无记录',
      todayBadge: '今天',
      btnRefresh: '刷新',
      exportJson: '导出 JSON',
      exportCsv: '导出 CSV',
      btnSettings: '设置',
      kpiTotal: '总 Token 消耗',
      kpiCache: '缓存命中率',
      kpiCost: 'API 等效估算',
      kpiReqs: '有效执行',
      avgPerReq: '均次消耗',
      latestTurn: '最近一轮',
      cumulative: '累计均值',
      pricedCoverage: '已定价覆盖率',
      trendTitle: '日 Token 消耗趋势',
      layoutStacked: '堆叠',
      layoutPaired: '并列',
      cacheHitRate: '缓存命中率',
      reasoningIncluded: '其中推理',
      missingBreakdown: '无平台明细',
      heatmapTitle: '近 30 天活跃热力图',
      less: '低',
      more: '高',
      seriesCache: '缓存读取',
      seriesInput: '普通输入',
      seriesOutput: '输出',
      quotasTitle: '平台额度',
      awaitingReset: '已到预计重置时间，等待新活动',
      planRestrictedPrefix: '当前套餐无权限：',
      noData: '暂无数据',
      creditsLabel: 'Credits / 套餐',
      quota5h: '5 小时额度',
      quota7d: '每周额度',
      quota30d: '每月额度',
      quota1d: '每日额度',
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
      themeDark: '石墨黑',
      themeLight: '瓷白',
      langLabel: '显示语言',
      taskbarPosLabel: '任务栏位置',
      taskbarLeft: '左侧',
      taskbarRight: '右侧',
      opacityLabel: '不透明度',
      cfgCodexEnabled: '监控 Codex',
      cfgAgEnabled: '监控 Antigravity',
      cfgStartOnLogin: 'Windows 开机自启动',
      cfgLowThreshold: '低额度告警阈值',
      remaining: '剩余',
      used: '已用',
      resetsIn: '重置倒计时',
      observedAt: '观测于',
      updatedPrefix: '更新于 ',
      accountsTitle: '多账号管理与额度对比',
      allAccounts: '全部账号',
      accountFilter: name => '仅看账号：' + name,
      accountEmpty: '尚未从本机或同步设备识别到账号。',
      accountActive: '当前登录',
      accountSeen: relative => '上次观测于 ' + relative,
      archivedAccounts: n => '已归档账号（' + n + '）',
      renameAccount: '编辑备注',
      accountAlias: '备注名（留空可清除）',
      accountAliasError: '请输入不超过 48 字的备注名，可使用字母、数字、空格及常见连接符。请勿填写邮箱或客户端账号 ID。',
      saveAccount: '保存',
      archiveAccount: '归档',
      restoreAccount: '恢复',
      deleteAccount: '删除',
      switchBeforeDelete: '切换到其他账号后再删除。',
      devicesTitle: '设备列表与同步状态',
      allDevices: '全部设备',
      recoveryTitle: '配置恢复与设备身份保护',
      backupSaved: '原配置已自动备份至 ',
      pausedPublication: '为保护设备身份，已暂停发布快照：',
      dismiss: '关闭',
      candidate: '疑似同机旧设备',
      retireRecommended: '退役旧设备（推荐）',
      retire_device: '退役',
      restore_device: '恢复',
      claim_device: '认领旧身份',
      retiredDevices: n => `已退役设备（${n}，已排除统计）`,
      orphan: '缺少正式快照',
      published: '最后发布',
      neverPublished: '无发布记录',
      history: '历史快照',
      deduction: '预计从总计扣除',
      requests: '次请求',
      retireTitle: '退役这台设备？',
      retireNote: '将保留当前身份并排除该设备的重复统计。退役可随时撤销，且会同步到同组其他设备。',
      claimTitle: '认领这台设备的旧身份？',
      claimNote: '本机将切回这个旧设备 ID，并自动退役当前临时身份。同组其他设备将自动接收新代次快照。',
      cancel: '取消',
      working: '处理中…',
      deviceDone: '设备状态已更新',
      deviceChanged: '设备状态已变化，请重新选择。',
      refreshing: '正在刷新…',
      hostBusy: '操作过于频繁，请稍后重试。',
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
      syncSetupHint: '连接坚果云 WebDAV 后，可按设备查看用量与额度。',
      webdavMode: '坚果云 WebDAV',
      connectDrive: '连接坚果云 WebDAV',
      driveSetupHint: '在本机输入坚果云账号邮箱和应用密码。两台设备使用同一账号和同步组。',
      drivePending: '待云端确认',
      driveConfirmed: '云端已确认 ',
      btnConfigureSync: '去配置同步',
      syncSectionTitle: '多设备同步',
      cfgSyncEnabled: '启用同步',
      cfgSyncDir: '同步位置',
      btnPickFolder: '选择文件夹...',
      syncDirUnset: '尚未连接，可选择坚果云 WebDAV 或本地目录',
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
      pageOverview: 'Overview',
      pageCalendar: 'Calendar',
      rangeToday: 'Today',
      range7d: 'Last 7d',
      range30d: 'Last 30d',
      days7: '7d',
      days14: '14d',
      days30: '30d',
      calToday: 'This Month',
      calSummaryTitle: 'Monthly Summary',
      calActiveDays: 'Active Days',
      calDailyAvg: 'Daily Avg',
      calPeakDay: 'Peak Day',
      calNoUsage: 'No usage recorded',
      todayBadge: 'Today',
      btnRefresh: 'Refresh',
      exportJson: 'Export JSON',
      exportCsv: 'Export CSV',
      btnSettings: 'Settings',
      kpiTotal: 'Total Tokens',
      kpiCache: 'Cache Hit Rate',
      kpiCost: 'API-Equivalent Est.',
      kpiReqs: 'Requests',
      avgPerReq: 'Avg / req',
      latestTurn: 'Latest Turn',
      cumulative: 'Cumulative',
      pricedCoverage: 'Priced coverage',
      trendTitle: 'Daily Token Trend',
      layoutStacked: 'Stacked',
      layoutPaired: 'Paired',
      cacheHitRate: 'Cache hit rate',
      reasoningIncluded: 'Of which reasoning',
      missingBreakdown: 'Platform breakdown unavailable',
      heatmapTitle: '30-Day Activity Heatmap',
      less: 'Less',
      more: 'More',
      seriesCache: 'Cache Read',
      seriesInput: 'Uncached In',
      seriesOutput: 'Output',
      quotasTitle: 'Usage & Quotas',
      awaitingReset: 'Reset time reached — awaiting new activity',
      planRestrictedPrefix: 'Plan restricted: ',
      noData: 'No Data',
      creditsLabel: 'Credits / Plan',
      quota5h: '5h limit',
      quota7d: 'Weekly limit',
      quota30d: 'Monthly limit',
      quota1d: 'Daily limit',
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
      themeDark: 'Graphite',
      themeLight: 'Porcelain',
      langLabel: 'Language',
      taskbarPosLabel: 'Taskbar Position',
      taskbarLeft: 'Left',
      taskbarRight: 'Right',
      opacityLabel: 'Opacity',
      cfgCodexEnabled: 'Track Codex',
      cfgAgEnabled: 'Track Antigravity',
      cfgStartOnLogin: 'Start on Windows login',
      cfgLowThreshold: 'Low-quota alert threshold',
      remaining: 'left',
      used: 'used',
      resetsIn: 'Resets in',
      observedAt: 'Observed',
      updatedPrefix: 'Updated ',
      accountsTitle: 'Accounts & Quota Comparison',
      allAccounts: 'All Accounts',
      accountFilter: name => 'Account: ' + name,
      accountEmpty: 'No accounts detected locally or on synced devices.',
      accountActive: 'Signed in',
      accountSeen: relative => 'Last seen ' + relative,
      archivedAccounts: n => 'Archived accounts (' + n + ')',
      renameAccount: 'Edit alias',
      accountAlias: 'Alias (leave blank to clear)',
      accountAliasError: 'Use up to 48 letters, numbers, spaces or common separators. Keep emails and client account IDs out of aliases.',
      saveAccount: 'Save',
      archiveAccount: 'Archive',
      restoreAccount: 'Restore',
      deleteAccount: 'Delete',
      switchBeforeDelete: 'Switch accounts before deleting this profile.',
      devicesTitle: 'Devices & Sync Status',
      allDevices: 'All Devices',
      recoveryTitle: 'Configuration recovery and device identity protection',
      backupSaved: 'Original configuration backed up to ',
      pausedPublication: 'Snapshot publication paused to protect your device identity: ',
      dismiss: 'Dismiss',
      candidate: 'Possible previous identity on this PC',
      retireRecommended: 'Retire old device (recommended)',
      retire_device: 'Retire',
      restore_device: 'Restore',
      claim_device: 'Claim old identity',
      retiredDevices: n => `Retired devices (${n}, excluded from totals)`,
      orphan: 'Missing snapshot',
      published: 'Last published',
      neverPublished: 'No publication recorded',
      history: 'Snapshot history',
      deduction: 'Estimated reduction in totals',
      requests: 'requests',
      retireTitle: 'Retire this device?',
      retireNote: 'Keep the current identity and exclude this device from totals. You can restore it at any time. The change syncs to other devices in the group.',
      claimTitle: 'Claim this previous identity?',
      claimNote: 'This PC will switch to the old device ID and automatically retire its temporary identity. Other devices in the group will receive the new snapshot generation.',
      cancel: 'Cancel',
      working: 'Working…',
      deviceDone: 'Device status updated',
      deviceChanged: 'Device status changed. Select the device again.',
      refreshing: 'Refreshing…',
      hostBusy: 'Too many requests. Try again in a moment.',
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
      syncSetupHint: 'Connect Nutstore WebDAV to view usage and quotas across your devices.',
      webdavMode: 'Nutstore WebDAV',
      connectDrive: 'Connect Nutstore WebDAV',
      driveSetupHint: 'Enter your Nutstore email and an app password. Use the same account and sync group on both PCs.',
      drivePending: 'Awaiting cloud confirmation',
      driveConfirmed: 'Cloud confirmed ',
      btnConfigureSync: 'Configure Sync',
      syncSectionTitle: 'Multi-device sync',
      cfgSyncEnabled: 'Enable sync',
      cfgSyncDir: 'Sync location',
      btnPickFolder: 'Choose Folder...',
      syncDirUnset: 'Choose Nutstore WebDAV or a local folder',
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

  const providers = ['antigravity', 'codex'];
  const providerNames = { codex: 'Codex', antigravity: 'Antigravity' };
  const tiers = ['cache', 'input', 'output'];
  const tierLabels = ['seriesCache', 'seriesInput', 'seriesOutput'];
  const layoutKey = 'tokenpulse.trend.layout';
  let trendLayout = 'stacked';
  try {
    if (localStorage.getItem(layoutKey) === 'paired') trendLayout = 'paired';
  } catch { /* Storage may be unavailable in the embedded browser. */ }

  const uiState = {
    page: 'overview',
    provider: 'all',
    range: 'today',
    trendDays: 7,
    calYear: null,
    calMonth: null,
    calSelectedDate: null,
    deviceId: null,
    accountId: null,
    config: {
      theme: 'Light',
      language: 'ZhCn',
      taskbar_position: 'Right',
      overlay_opacity_pct: 90,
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
      current_version: '1.7.0',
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
    if (n >= 1e3) return `${(n / 1e3).toFixed(1).replace(/\.0$/, '')}K`;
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

  function periodMinutes(kind) {
    if (kind === 'FiveHour') return 300;
    if (kind === 'Weekly') return 10080;
    const m = kind && typeof kind === 'object' ? kind.Unknown : null;
    return Number.isFinite(m) && m > 0 ? m : 0;
  }

  function periodLabel(q) {
    if (q.period_kind === 'FiveHour') return t('quota5h');
    if (q.period_kind === 'Weekly') return t('quota7d');
    const mins = q.period_kind && typeof q.period_kind === 'object' ? q.period_kind.Unknown : null;
    if (Number.isFinite(mins) && mins > 0) {
      const zh = uiState.config.language !== 'EnUs';
      if (mins >= 40320 && mins <= 44640) return t('quota30d');
      if (mins === 1440) return t('quota1d');
      if (mins % 1440 === 0) return zh ? `${mins / 1440} 天额度` : `${mins / 1440}d limit`;
      if (mins % 60 === 0) return zh ? `${mins / 60} 小时额度` : `${mins / 60}h limit`;
      return zh ? `${mins} 分钟额度` : `${mins}m limit`;
    }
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

  function positionTip(evt) {
    const tip = document.getElementById('floating-tip');
    const edge = 8;
    const left = Math.min(evt.clientX + 12, window.innerWidth - tip.offsetWidth - edge);
    const below = evt.clientY + 12;
    const top = below + tip.offsetHeight <= window.innerHeight - edge
      ? below : evt.clientY - tip.offsetHeight - 12;
    tip.style.left = `${Math.max(edge, left)}px`;
    tip.style.top = `${Math.max(edge, top)}px`;
  }

  function showTip(evt, content) {
    const tip = document.getElementById('floating-tip');
    tip.replaceChildren(content);
    tip.classList.add('visible');
    positionTip(evt);
  }

  function hideTip() {
    document.getElementById('floating-tip').classList.remove('visible');
  }

  let toastTimer;
  function showToast(msg) {
    const node = document.getElementById('status-toast');
    node.textContent = msg;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { node.textContent = ''; }, 3000);
  }

  function quotaColor(usedPct, provider = 'antigravity') {
    const rem = 100 - usedPct;
    if (rem <= 10) return 'var(--danger)';
    if (rem <= 25) return 'var(--warn)';
    return provider === 'codex' ? 'var(--accent-codex)' : 'var(--accent-ag)';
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

  function tierValues(m = {}) {
    return [m.cache_read_tokens || 0, (m.non_cached_input_tokens || 0) + (m.cache_creation_tokens || 0), m.output_tokens || 0];
  }

  function tierColor(provider, index) {
    const palette = provider === 'antigravity' ? 'ag' : 'codex';
    return `var(--${palette}-${tiers[index]})`;
  }

  function renderTokenBar(metrics, models) {
    const bar = document.getElementById('kpi-stack-bar');
    const summary = document.getElementById('kpi-total-sub');
    const shareBox = document.getElementById('kpi-platform-shares');
    bar.replaceChildren();
    summary.replaceChildren();
    shareBox.replaceChildren();
    const values = tierValues(metrics);
    values.forEach((v, i) => {
      const item = el('span', 'kpi-break-item');
      item.append(el('i', `legend-swatch sw-${tiers[i]}`), el('span', '', t(tierLabels[i])), el('strong', '', fmtTokens(v)));
      summary.appendChild(item);
    });
    if (!metrics.total_tokens) return;

    let groups = [{ provider: uiState.provider, values, total: metrics.total_tokens }];
    if (uiState.provider === 'all' && Array.isArray(models)) {
      const fields = ['cache_read_tokens', 'non_cached_input_tokens', 'cache_creation_tokens', 'output_tokens',
        'reasoning_output_tokens', 'total_tokens', 'request_count'];
      const byProvider = Object.fromEntries(providers.map(p => [p, Object.fromEntries(fields.map(f => [f, 0]))]));
      for (const row of models) {
        if (!providers.includes(row.provider)) continue;
        for (const f of fields) byProvider[row.provider][f] += row.metrics[f] || 0;
      }
      if (fields.every(f => byProvider.codex[f] + byProvider.antigravity[f] === (metrics[f] || 0))) {
        groups = providers.map(provider => ({
          provider, values: tierValues(byProvider[provider]), total: byProvider[provider].total_tokens,
        })).filter(g => g.total > 0);
        for (const g of groups) {
          const item = el('span', 'kpi-share-item');
          const dot = g.provider === 'codex' ? 'dot-codex' : 'dot-ag';
          item.append(el('i', `provider-dot ${dot}`), el('span', '', `${providerNames[g.provider]} ${fmtPct(g.total / metrics.total_tokens)}`));
          shareBox.appendChild(item);
        }
      }
    }
    for (const g of groups) {
      const group = el('div', 'stack-provider');
      group.style.flexGrow = g.total;
      g.values.forEach((v, i) => {
        if (!v) return;
        const part = el('span');
        part.style.flexGrow = v;
        part.style.backgroundColor = tierColor(g.provider, i);
        group.appendChild(part);
      });
      bar.appendChild(group);
    }
  }

  function totalOnlyDay(day) {
    return day.total_tokens > 0 && !providers.some(p => day[p]?.total_tokens > 0);
  }

  function dayTooltip(day, active) {
    const card = el('div', 'tip-card tnum');
    const count = n => (n || 0).toLocaleString();
    card.append(el('strong', '', fmtDateUtc(day.date_utc_start_ms)),
      el('div', 'tip-summary', `${t('kpiTotal')} ${count(day.total_tokens)} · ${count(day.request_count)} ${t('requests')}`));
    if (totalOnlyDay(day)) {
      card.appendChild(el('div', 'tip-line', t('missingBreakdown')));
      return card;
    }
    for (const provider of active) {
      const m = day[provider] || {};
      const section = el('div', 'tip-provider');
      const heading = el('div', 'tip-heading');
      const dot = provider === 'codex' ? 'dot-codex' : 'dot-ag';
      heading.append(el('i', `provider-dot ${dot}`), el('strong', '', providerNames[provider]), el('strong', '', count(m.total_tokens)));
      const [cache, input, output] = tierValues(m);
      const denominator = cache + (m.non_cached_input_tokens || 0);
      section.append(heading,
        el('div', 'tip-line', `${t('cacheHitRate')} ${fmtPct(denominator ? cache / denominator : null)}`),
        el('div', 'tip-line', `${t('seriesCache')} ${count(cache)} · ${t('seriesInput')} ${count(input)}`),
        el('div', 'tip-line', `${t('seriesOutput')} ${count(output)} · ${t('reasoningIncluded')} ${count(m.reasoning_output_tokens)}`));
      card.appendChild(section);
    }
    return card;
  }

  // Keep small segments visible. Borrow their extra height from the tallest
  // segments, preserving the scaled column height whenever it can fit the floors.
  function segmentHeights(values, scaledHeight) {
    const minimum = 2.5;
    const sum = values.reduce((a, b) => a + b, 0);
    if (!sum) return values.map(() => 0);
    const budget = Math.max(scaledHeight, minimum * values.filter(v => v > 0).length);
    const heights = values.map(v => v ? Math.max(minimum, budget * v / sum) : 0);
    let excess = heights.reduce((a, b) => a + b, 0) - budget;
    const tallest = heights.map((_, i) => i).sort((a, b) => heights[b] - heights[a]);
    for (const i of tallest) {
      if (excess <= 0 || heights[i] <= minimum) break;
      const take = Math.min(excess, heights[i] - minimum);
      heights[i] -= take;
      excess -= take;
    }
    return heights;
  }

  function drawColumn(dayGroup, day, active, x, width, baseline, scale, dayIndex) {
    const blocks = active.filter(p => day[p]?.total_tokens > 0);
    const gap = blocks.length > 1 ? 2.5 : 0;
    const height = blocks.reduce((h, p) => h + day[p].total_tokens * scale, 0);
    const heights = segmentHeights(blocks.flatMap(p => tierValues(day[p])), height - gap);
    let y = baseline;
    blocks.forEach((p, index) => {
      if (index) y -= gap;
      const segments = heights.slice(3 * index, 3 * index + 3);
      const blockHeight = segments.reduce((a, b) => a + b, 0);
      const id = `trend-clip-${dayIndex}-${p}`;
      const clip = svgEl('clipPath', { id });
      clip.appendChild(svgEl('rect', { x, y: y - blockHeight, width, height: blockHeight, rx: Math.min(3, blockHeight / 2) }));
      const group = svgEl('g', { 'clip-path': `url(#${id})` });
      segments.forEach((h, i) => {
        if (!h) return;
        y -= h;
        group.appendChild(svgEl('rect', { x, y, width, height: h, fill: tierColor(p, i) }));
      });
      dayGroup.append(clip, group);
    });
  }

  function renderTrend(cells) {
    hideTip();
    const active = uiState.provider === 'all' ? providers : [uiState.provider];
    const paired = active.length === 2 && trendLayout === 'paired';
    document.getElementById('trend-layout').classList.toggle('hidden', active.length === 1);
    document.getElementById('trend-legend').dataset.provider = uiState.provider;
    document.querySelectorAll('[data-legend-provider]').forEach(item => {
      item.classList.toggle('hidden', !active.includes(item.dataset.legendProvider));
    });
    document.querySelectorAll('[data-layout]').forEach(button => {
      const selected = button.dataset.layout === trendLayout;
      button.classList.toggle('active', selected);
      button.setAttribute('aria-pressed', String(selected));
    });
    document.querySelectorAll('[data-trend-days]').forEach(button => {
      const selected = Number(button.dataset.trendDays) === uiState.trendDays;
      button.classList.toggle('active', selected);
      button.setAttribute('aria-pressed', String(selected));
    });
    const list = Array.isArray(cells) ? cells : [];
    const host = document.getElementById('trend-chart');
    host.replaceChildren();
    const recent = list.slice(-uiState.trendDays);
    const W = Math.max(460, Math.round(host.clientWidth || 700));
    const H = 240;
    const pad = { top: 14, right: 10, bottom: 26, left: 48 };
    const plotW = W - pad.left - pad.right;
    const plotH = H - pad.top - pad.bottom;
    const dailyMax = recent.map(d => {
      if (totalOnlyDay(d)) return d.total_tokens;
      const totals = active.map(p => d[p]?.total_tokens || 0);
      return paired ? Math.max(...totals) : totals.reduce((a, b) => a + b, 0);
    });
    const maxVal = Math.max(1, ...dailyMax) * 1.15;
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

    const n = recent.length;
    const slotW = plotW / Math.max(1, n);
    const barW = Math.min(38, Math.max(4, slotW * 0.64));
    const pairGap = slotW > 22 ? 2 : 1;
    const baseline = pad.top + plotH;
    recent.forEach((day, i) => {
      const left = pad.left + i * slotW;
      const center = left + slotW / 2;
      const group = svgEl('g', { class: 'trend-day', tabindex: 0,
        'aria-label': `${fmtDateUtc(day.date_utc_start_ms)}, ${fmtTokens(day.total_tokens)} Token` });
      group.appendChild(svgEl('rect', { class: 'day-band', x: left + 1, y: pad.top,
        width: Math.max(2, slotW - 2), height: plotH, rx: 4 }));
      if (totalOnlyDay(day)) {
        const height = Math.max(2.5, day.total_tokens * plotH / maxVal);
        group.appendChild(svgEl('rect', { x: center - barW / 2, y: baseline - height,
          width: barW, height, rx: Math.min(3, barW / 2), fill: 'var(--text-muted)' }));
      } else if (paired) {
        const width = Math.max(2, (barW - pairGap) / 2);
        active.forEach((p, j) => drawColumn(group, day, [p], center - barW / 2 + j * (width + pairGap),
          width, baseline, plotH / maxVal, i));
      } else {
        drawColumn(group, day, active, center - barW / 2, barW, baseline, plotH / maxVal, i);
      }
      const showLabel = n <= 10 || (n <= 16 ? (i % 2 === 0 || i === n - 1)
        : (i === 0 || i === n - 1 || (i % 5 === 0 && n - 1 - i > 2)));
      if (showLabel) {
        const label = svgEl('text', {
          x: center, y: H - 7, 'text-anchor': 'middle', fill: 'var(--text-muted)',
          'font-size': 10.5, 'font-family': 'var(--font-mono)',
        });
        label.textContent = fmtDateUtc(day.date_utc_start_ms).slice(5);
        group.appendChild(label);
      }
      group.addEventListener('pointerenter', e => showTip(e, dayTooltip(day, active)));
      group.addEventListener('pointermove', positionTip);
      group.addEventListener('pointerleave', hideTip);
      group.addEventListener('focus', () => {
        const r = group.getBoundingClientRect();
        showTip({ clientX: r.left + r.width / 2, clientY: r.top }, dayTooltip(day, active));
      });
      group.addEventListener('blur', hideTip);
      group.addEventListener('keydown', e => { if (e.key === 'Escape') hideTip(); });
      svg.appendChild(group);
    });
    host.appendChild(svg);
  }

  function cellTotals(cell, provider) {
    if (!cell) return { total: 0, reqs: 0 };
    if (provider === 'antigravity') return { total: cell.antigravity?.total_tokens || 0, reqs: cell.antigravity?.request_count || 0 };
    if (provider === 'codex') return { total: cell.codex?.total_tokens || 0, reqs: cell.codex?.request_count || 0 };
    return { total: cell.total_tokens || 0, reqs: cell.request_count || 0 };
  }

  function fillStackBar(bar, groups) {
    bar.replaceChildren();
    for (const g of groups) {
      if (!g.total) continue;
      const wrap = el('div', 'stack-provider');
      wrap.style.flexGrow = g.total;
      g.values.forEach((v, i) => {
        if (!v) return;
        const seg = el('span');
        seg.style.flexGrow = v;
        seg.style.backgroundColor = tierColor(g.provider, i);
        wrap.appendChild(seg);
      });
      bar.appendChild(wrap);
    }
  }

  function renderCalendar(cells) {
    const en = uiState.config.language === 'EnUs';
    const active = uiState.provider === 'all' ? providers : [uiState.provider];
    const now = new Date();
    const todayKey = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
    if (uiState.calYear == null || uiState.calMonth == null) {
      uiState.calYear = now.getFullYear();
      uiState.calMonth = now.getMonth();
    }
    const year = uiState.calYear;
    const month = uiState.calMonth;
    const map = new Map();
    let minYM = now.getFullYear() * 12 + now.getMonth() - 11;
    for (const c of (Array.isArray(cells) ? cells : [])) {
      const k = fmtDateUtc(c.date_utc_start_ms);
      map.set(k, c);
      const d = new Date(c.date_utc_start_ms);
      minYM = Math.min(minYM, d.getFullYear() * 12 + d.getMonth());
    }
    const curYM = year * 12 + month;
    const nowYM = now.getFullYear() * 12 + now.getMonth();
    document.getElementById('cal-prev').disabled = curYM <= minYM;
    document.getElementById('cal-next').disabled = curYM >= nowYM;
    document.getElementById('cal-today').disabled = curYM === nowYM && uiState.calSelectedDate === todayKey;
    const enMonths = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
    document.getElementById('cal-month-title').textContent = en ? `${enMonths[month]} ${year}` : `${year} 年 ${month + 1} 月`;

    const badge = document.getElementById('cal-provider-badge');
    badge.className = uiState.provider === 'antigravity' ? 'badge badge-ag' : uiState.provider === 'codex' ? 'badge badge-codex' : 'badge badge-neutral';
    badge.textContent = uiState.provider === 'all' ? t('filterAll') : providerNames[uiState.provider];

    const wk = document.getElementById('cal-weekdays');
    wk.replaceChildren(...(en ? ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'] : ['一', '二', '三', '四', '五', '六', '日']).map(d => el('span', '', d)));

    const daysInMonth = new Date(year, month + 1, 0).getDate();
    const firstOffset = (new Date(year, month, 1).getDay() + 6) % 7;
    const prevDays = new Date(year, month, 0).getDate();
    let monthTotal = 0, activeDays = 0, monthMax = 0, peakKey = null, peakVal = 0, lastActiveKey = null;
    const sumByP = { antigravity: [0, 0, 0], codex: [0, 0, 0] };
    const monthEntries = [];
    for (let day = 1; day <= daysInMonth; day++) {
      const key = `${year}-${String(month + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
      const cell = map.get(key);
      const { total, reqs } = cellTotals(cell, uiState.provider);
      monthEntries.push({ day, key, cell, total, reqs });
      if (total > 0) {
        monthTotal += total;
        activeDays++;
        lastActiveKey = key;
        if (total > monthMax) monthMax = total;
        if (total > peakVal) { peakVal = total; peakKey = key; }
        for (const p of active) {
          const tv = tierValues(cell?.[p]);
          tv.forEach((v, idx) => { sumByP[p][idx] += v; });
        }
      }
    }
    const prefix = `${year}-${String(month + 1).padStart(2, '0')}-`;
    if (!uiState.calSelectedDate || !uiState.calSelectedDate.startsWith(prefix)) {
      uiState.calSelectedDate = curYM === nowYM ? todayKey : (lastActiveKey || `${prefix}01`);
    }

    const grid = document.getElementById('cal-days');
    grid.replaceChildren();
    for (let i = firstOffset - 1; i >= 0; i--) {
      const ghost = el('div', 'cal-cell cal-out');
      ghost.append(el('span', 'cal-day-num', String(prevDays - i)));
      grid.append(ghost);
    }
    for (const item of monthEntries) {
      const future = item.key > todayKey;
      const lv = item.total <= 0 || !monthMax ? 0 : Math.min(4, Math.ceil((item.total / monthMax) * 4));
      const cls = ['cal-cell', `hm-lv-${lv}`];
      if (future) cls.push('cal-future');
      if (item.key === todayKey) cls.push('cal-today');
      if (item.key === uiState.calSelectedDate) cls.push('cal-selected');
      const btn = el('button', cls.join(' '));
      btn.type = 'button';
      btn.append(el('span', 'cal-day-num', String(item.day)));
      if (item.total > 0) btn.append(el('span', 'cal-day-val', fmtTokens(item.total)));
      if (!future) {
        btn.addEventListener('click', () => {
          uiState.calSelectedDate = item.key;
          renderCalendar(uiState.snapshot?.daily_heatmap);
        });
        if (item.cell && item.total > 0) {
          btn.addEventListener('pointerenter', e => showTip(e, dayTooltip(item.cell, active)));
          btn.addEventListener('pointermove', positionTip);
          btn.addEventListener('pointerleave', hideTip);
        }
      }
      grid.append(btn);
    }
    const tail = (7 - ((firstOffset + daysInMonth) % 7)) % 7;
    for (let i = 1; i <= tail; i++) {
      const ghost = el('div', 'cal-cell cal-out');
      ghost.append(el('span', 'cal-day-num', String(i)));
      grid.append(ghost);
    }

    document.getElementById('cal-month-total').textContent = monthTotal > 0 ? fmtTokens(monthTotal) : '—';
    fillStackBar(document.getElementById('cal-month-bar'), active.map(p => ({
      provider: p, values: sumByP[p], total: sumByP[p].reduce((a, b) => a + b, 0),
    })));
    const stats = document.getElementById('cal-month-stats');
    stats.replaceChildren();
    const s1 = el('div', 'cal-stat');
    s1.append(el('span', '', t('calActiveDays')), el('strong', '', `${activeDays} / ${daysInMonth}`));
    const s2 = el('div', 'cal-stat');
    s2.append(el('span', '', t('calDailyAvg')), el('strong', '', activeDays ? fmtTokens(Math.round(monthTotal / activeDays)) : '—'));
    const s3 = el('button', 'cal-stat cal-stat-btn');
    s3.type = 'button';
    s3.append(el('span', '', t('calPeakDay')), el('strong', '', peakKey ? `${peakKey.slice(5)} · ${fmtTokens(peakVal)}` : '—'));
    if (peakKey) s3.addEventListener('click', () => { uiState.calSelectedDate = peakKey; renderCalendar(uiState.snapshot?.daily_heatmap); });
    stats.append(s1, s2, s3);

    // Selected day breakdown
    const selKey = uiState.calSelectedDate;
    const selCell = map.get(selKey);
    const { total: selTotal, reqs: selReqs } = cellTotals(selCell, uiState.provider);
    const dayTitle = document.getElementById('cal-day-title');
    dayTitle.replaceChildren(el('span', '', selKey));
    if (selKey === todayKey) dayTitle.append(el('span', 'badge badge-neutral', t('todayBadge')));
    document.getElementById('cal-day-meta').textContent = selTotal > 0 ? `${fmtTokens(selTotal)} · ${selReqs.toLocaleString()} ${t('requests')}` : '';
    const dayBody = document.getElementById('cal-day-body');
    dayBody.replaceChildren();
    if (!selCell || selTotal <= 0) {
      dayBody.append(el('div', 'empty-state', t('calNoUsage')));
      return;
    }
    const dayBar = el('div', 'stack-bar');
    fillStackBar(dayBar, active.map(p => ({ provider: p, values: tierValues(selCell[p]), total: selCell[p]?.total_tokens || 0 })));
    dayBody.append(dayBar);
    for (const p of active) {
      const m = selCell[p];
      if (!m || !m.total_tokens) continue;
      const box = el('div', 'cal-prov-box');
      const head = el('div', 'cal-prov-head');
      const [cache, input, output] = tierValues(m);
      const denom = cache + (m.non_cached_input_tokens || 0);
      head.append(
        el('i', `provider-dot ${p === 'codex' ? 'dot-codex' : 'dot-ag'}`),
        el('strong', '', providerNames[p]),
        el('span', 'muted-xs tnum', `${t('cacheHitRate')} ${fmtPct(denom ? cache / denom : null)}`),
        el('strong', 'mono tnum', fmtTokens(m.total_tokens)),
      );
      const gridM = el('div', 'cal-prov-metrics tnum');
      const col = (lbl, val) => { const d = el('div'); d.append(el('span', '', lbl), el('strong', 'mono', val)); return d; };
      const outTxt = m.reasoning_output_tokens > 0 ? `${fmtTokens(output)} (${fmtTokens(m.reasoning_output_tokens)})` : fmtTokens(output);
      gridM.append(col(t('seriesCache'), fmtTokens(cache)), col(t('seriesInput'), fmtTokens(input)), col(t('seriesOutput'), outTxt));
      box.append(head, gridM);
      dayBody.append(box);
    }
  }

  function quotaRing(percent, provider = 'antigravity') {
    const svg = svgEl('svg', { width: 20, height: 20, viewBox: '0 0 20 20', 'aria-hidden': true });
    const circle = { cx: 10, cy: 10, r: 7.8, fill: 'none', 'stroke-width': 2.1 };
    svg.append(svgEl('circle', { ...circle, stroke: 'var(--track)' }));
    if (percent > 0) svg.append(svgEl('circle', { ...circle, pathLength: 100,
      stroke: quotaColor(100 - percent, provider), 'stroke-dasharray': `${percent} 100`,
      'stroke-linecap': 'round', transform: 'rotate(-90 10 10)' }));
    return svg;
  }

  function quotaGroups(p) {
    const codex = p.provider === 'codex';
    const groups = new Map();
    for (const q of p.quotas || []) {
      if (q.state?.ContextUsage || (codex && isProPlan(p.credits?.plan_type) && q.period_kind === 'FiveHour')) continue;
      const name = codex || q.state?.TokenWindow ? '' : q.target_label;
      if (!groups.has(name)) groups.set(name, []);
      groups.get(name).push(q);
    }
    for (const [name, rows] of groups) {
      if (codex || !name) continue;
      const periods = ['Weekly', 'FiveHour'];
      if (!rows.some(q => periods.includes(q.period_kind))) continue;
      // Only a group with an explicit window gets a placeholder for its missing peer.
      for (const period of periods) {
        if (!rows.some(q => q.period_kind === period)) rows.push({ period_kind: period, state: 'NoData' });
      }
    }
    return groups;
  }

  function antigravityQuota(q, snapshotAt, now, cached) {
    const st = q.state;
    const en = uiState.config.language === 'EnUs';
    const active = st?.Active;
    const awaiting = st?.AwaitingNewActivity;
    const resetAt = st?.UnknownBalance?.resets_at_ms ?? awaiting?.expired_at_ms ??
      (Number.isFinite(active?.resets_in_ms) && Number.isFinite(snapshotAt) ? snapshotAt + active.resets_in_ms : null);
    const left = resetAt == null ? null : resetAt - now;
    const expired = !!awaiting || (left != null && left <= 0);
    const raw = active?.remaining_pct ?? (Number.isFinite(awaiting?.last_used_pct) ? 100 - awaiting.last_used_pct : null);
    const pct = Number.isFinite(raw) && raw >= 0 && raw <= 100 ? Math.round(raw) : null;
    let value = '—';
    if (pct != null) {
      value = en ? `${pct}% left` : `剩余 ${pct}%`;
      if (expired) value = en ? `Previously ${pct}% left` : `上次剩余 ${pct}%`;
    }
    if (st?.PlanRestricted) value = en ? 'Plan restricted' : '套餐受限';
    const reset = expired ? t('awaitingReset') : fmtResetTarget(left, now) || st?.PlanRestricted?.reason;
    const source = cached ? (en ? 'Cached snapshot' : '缓存快照') : (en ? 'Local snapshot' : '本地快照');
    const observed = q.observed_at_ms == null ? '' : `${source} · ${fmtDateTimeLocal(q.observed_at_ms)}`;
    const detail = [reset, observed].filter(Boolean).join(' · ');
    return { value, pct, detail, nextTick: left > 0 ? Math.min(left, 60000) : Infinity };
  }

  let quotaTimer;
  function renderQuotas(providerList = [], snap = uiState.snapshot) {
    clearTimeout(quotaTimer);
    const now = Date.now();
    let nextTick = Infinity;
    const stack = document.getElementById('detail-quota-stack');
    const en = uiState.config.language === 'EnUs';
    stack.replaceChildren();
    const ordered = (providerList || []).slice().sort((a, b) =>
      (a.provider === 'antigravity' ? 0 : 1) - (b.provider === 'antigravity' ? 0 : 1));
    for (const p of ordered) {
      const codex = p.provider === 'codex';
      const groups = quotaGroups(p);
      if (!groups.size && !p.credits) continue;
      const section = el('section', 'quota-section');
      let offline = false;
      const entries = [...groups.entries()];
      if (codex) {
        const plan = p.credits?.plan_type ? String(p.credits.plan_type).trim() : '';
        const planTag = plan ? ` · ${plan[0].toUpperCase()}${plan.slice(1)}` : '';
        section.append(el('h4', '', `Codex${planTag}`));
      } else if (entries.every(([name]) => !name)) {
        section.append(el('h4', '', 'Antigravity'));
      }
      for (const [group, rawRows] of entries) {
        if (group) section.append(el('h4', '', group));
        const rows = codex
          ? rawRows.slice().sort((a, b) => periodMinutes(b.period_kind) - periodMinutes(a.period_kind))
          : rawRows;
        const latestReading = rows.reduce((at, q) => Math.max(at, q.observed_at_ms ?? 0), 0);
        for (const q of rows) {
          const st = q.state;
          const win = st?.TokenWindow;
          const row = el('div', 'usage-row');
          const left = el('div', 'usage-row-left');
          const right = el('div', 'usage-value tnum');
          let title = periodLabel(q);
          let meta = '';
          if (win) {
            offline = true;
            title = win.window_label + (en ? ' window usage' : ' 窗口消耗');
            right.textContent = fmtTokens(win.total_tokens) + ' tokens';
            right.classList.add('window-value');
            right.append(el('small', '', win.request_count + (en ? ' requests' : ' 次请求')));
            meta = en ? 'Window total' : '窗口累计';
          } else if (!codex) {
            const cached = p.availability === 'CachedOnly' || (q.observed_at_ms != null && q.observed_at_ms < latestReading);
            const { value, pct, detail, nextTick: tick } = antigravityQuota(q, snap?.updated_at_ms, now, cached);
            nextTick = Math.min(nextTick, tick);
            const valNode = el('span', '', value);
            if (pct != null && pct <= 25) valNode.style.color = quotaColor(100 - pct, p.provider);
            right.append(valNode);
            if (pct != null) right.append(quotaRing(pct, p.provider));
            meta = detail;
          } else {
            const active = st?.Active;
            const pct = active ? Math.max(0, Math.min(100, active.remaining_pct)) : null;
            const valText = active
              ? (en ? `${Math.round(pct)}% left` : `剩余 ${Math.round(pct)}%`)
              : st?.AwaitingNewActivity ? t('awaitingReset')
                : st?.PlanRestricted ? (en ? 'Plan restricted' : '套餐受限') : t('noData');
            const valNode = el('span', '', valText);
            if (pct != null && pct <= 25) valNode.style.color = quotaColor(100 - pct, p.provider);
            right.append(valNode, quotaRing(pct, p.provider));
            meta = active
              ? fmtResetTarget(active.resets_in_ms, snap?.updated_at_ms)
              : (st?.PlanRestricted?.reason || '');
          }
          meta = [meta, q.source_device_name].filter(Boolean).join(' · ');
          left.append(el('div', 'usage-row-title', title));
          if (meta) left.append(el('small', '', meta));
          row.title = fmtTime(q.observed_at_ms);
          row.append(left, right);
          section.append(row);
        }
      }
      if (p.credits) {
        const creditText = [t('creditsLabel'), p.credits.plan_type,
          p.credits.service_tier, formatCreditState(p.credits.state)].filter(Boolean).join(' · ');
        if (creditText) section.append(el('div', 'quota-credits-line', creditText));
      }
      if (offline) section.append(el('p', 'bridge-note', en
        ? 'Local Gemini balance: click Refresh, then switch to Antigravity and pause typing.'
        : '本机 Gemini 余额：点「刷新」，再切到 Antigravity 并暂停输入几秒。'));
      stack.append(section);
    }
    if (!stack.children.length) stack.append(el('div', 'empty-state', t('noData')));
    if (Number.isFinite(nextTick)) quotaTimer = setTimeout(() => renderQuotas(uiState.snapshot?.providers, uiState.snapshot), nextTick);
  }

  function postFilter() {
    postToHost('filter', {
      provider: uiState.provider,
      range: uiState.range,
      device_id: uiState.deviceId,
      account_id: uiState.accountId,
    });
  }

  let editingAccount = null;

  function accountButton(label, action) {
    const button = el('button', 'action-btn action-btn-sm', t(label));
    button.type = 'button';
    button.addEventListener('click', action);
    return button;
  }

  function accountQuota(q, provider, updatedAt) {
    const active = q.state?.Active;
    const group = el('div', 'account-quota');
    const title = [periodLabel(q), provider === 'antigravity' ? q.target_label : '']
      .filter((part, index, all) => part && all.indexOf(part) === index).join(' · ');
    const header = el('div', 'account-quota-head');
    const value = el('span', 'tnum', active
      ? t('remaining') + ' ' + fmtPct(active.remaining_pct / 100)
      : t(q.state?.AwaitingNewActivity ? 'awaitingReset' : 'noData'));
    header.append(el('span', '', title), value);
    group.append(header);
    if (active) {
      const progress = el('progress', 'account-quota-meter');
      progress.max = 100;
      progress.value = Math.min(100, Math.max(0, active.remaining_pct));
      progress.setAttribute('aria-label', title);
      progress.style.accentColor = quotaColor(100 - progress.value, provider);
      group.append(progress);
      if (active.resets_in_ms != null) {
        group.dataset.accountResets = String(updatedAt + active.resets_in_ms);
        group.append(el('small', 'account-reset'));
      }
    }
    return group;
  }

  function updateAccountTimes() {
    const now = Date.now();
    document.querySelectorAll('[data-account-last-seen]').forEach(node => {
      node.textContent = t('accountSeen')(fmtRelativeTime(Number(node.dataset.accountLastSeen), now));
    });
    document.querySelectorAll('[data-account-resets]').forEach(group => {
      const remaining = Number(group.dataset.accountResets) - now;
      group.querySelector('.account-reset').textContent = remaining > 0 ? fmtResetTarget(remaining, now) : '';
      if (remaining <= 0) {
        group.querySelector('progress').hidden = true;
        group.querySelector('.tnum').textContent = t('awaitingReset');
      }
    });
  }

  function accountCard(account, updatedAt) {
    const selected = uiState.accountId === account.account_id;
    const card = el('article', 'account-card');
    card.classList.toggle('account-selected', selected);
    const select = el('button', 'account-select');
    select.type = 'button';
    select.setAttribute('aria-pressed', String(selected));
    const provider = account.provider === 'codex' ? 'Codex' : 'Antigravity';
    const title = el('span', 'account-label');
    const dot = el('i', 'provider-dot ' + (account.provider === 'codex' ? 'dot-codex' : 'dot-ag'));
    dot.setAttribute('aria-hidden', 'true');
    title.append(dot, el('strong', '', account.display_label));
    const plan = account.plan_type || account.credits?.plan_type;
    if (plan) title.append(el('span', 'badge badge-neutral', plan));
    const identity = [provider, account.masked_identity, account.short_id].filter(Boolean).join(' · ');
    const status = el('small', account.is_active ? 'account-active' : '',
      account.is_active ? t('accountActive') : '');
    if (!account.is_active) status.dataset.accountLastSeen = String(account.last_seen_ms);
    select.append(title, el('small', '', identity), status);
    if (account.source_device_name) select.append(el('small', '', account.source_device_name));
    const chooseAccount = () => {
      uiState.accountId = selected ? null : account.account_id;
      if (!selected && uiState.provider !== 'all' && uiState.provider !== account.provider) {
        uiState.provider = 'all';
      }
      postFilter();
      render();
    };
    select.addEventListener('click', chooseAccount);
    card.addEventListener('click', event => {
      if (!event.target.closest('button')) chooseAccount();
    });
    card.append(select);

    const bars = el('div', 'account-quota-grid');
    for (const q of account.quotas || []) bars.append(accountQuota(q, account.provider, updatedAt));
    if (!bars.children.length) bars.append(el('small', '', t('noData')));
    card.append(bars);
    if (account.credits) {
      card.append(el('small', 'account-credits', [t('creditsLabel'),
        formatCreditState(account.credits.state)].filter(Boolean).join(' · ')));
    }
    const count = Number(account.range_requests || 0).toLocaleString();
    const usage = fmtTokens(account.range_tokens) + ' Token · ' + count + ' ' + t('requests');
    card.append(el('div', 'account-usage tnum', usage));

    const actions = el('div', 'device-actions');
    actions.append(accountButton('renameAccount', () => {
      const dialog = document.getElementById('account-alias-dialog');
      const input = document.getElementById('account-alias-input');
      editingAccount = account.account_id;
      document.getElementById('account-alias-target').textContent = identity;
      document.getElementById('account-alias-error').classList.add('hidden');
      input.setAttribute('aria-invalid', 'false');
      input.value = account.alias || '';
      dialog.showModal();
      input.select();
    }));
    actions.append(accountButton(account.archived ? 'restoreAccount' : 'archiveAccount', () => {
      postToHost(account.archived ? 'restore_account' : 'archive_account', { account_id: account.account_id });
    }));
    const remove = accountButton('deleteAccount', () => {
      postToHost('delete_account', { account_id: account.account_id });
    });
    remove.disabled = account.is_active;
    if (remove.disabled) remove.title = t('switchBeforeDelete');
    actions.append(remove);
    card.append(actions);
    return card;
  }

  function renderAccounts(snap) {
    const accounts = snap.accounts || [];
    const selected = accounts.find(a => a.account_id === uiState.accountId);
    const filter = document.getElementById('account-filter');
    filter.classList.toggle('hidden', !uiState.accountId);
    document.getElementById('account-filter-chip').textContent = uiState.accountId
      ? t('accountFilter')(selected?.display_label || '#' + uiState.accountId.split(':').pop().slice(0, 8))
      : '';
    const list = document.getElementById('account-list');
    const archive = document.getElementById('archived-account-list');
    list.replaceChildren();
    archive.replaceChildren();
    for (const account of accounts) {
      const target = account.archived ? archive : list;
      target.append(accountCard(account, snap.updated_at_ms));
    }
    if (!accounts.length) list.append(el('div', 'empty-state', t('accountEmpty')));
    document.getElementById('archived-accounts').classList.toggle('hidden', !archive.children.length);
    document.getElementById('archived-accounts-label').textContent = t('archivedAccounts')(archive.children.length);
    updateAccountTimes();
  }

  let dismissedNotice = null;
  let confirmation = null;
  let pendingDevice = null;

  function renderRecovery(notice) {
    const banner = document.getElementById('recovery-banner');
    if (!notice) dismissedNotice = null;
    banner.classList.toggle('hidden', !notice || notice === dismissedNotice);
    document.getElementById('recovery-message').textContent = (notice || '')
      .replace('Original saved to ', t('backupSaved'))
      .replace('Snapshot publication paused: ', t('pausedPublication'));
  }

  function deviceLabel(dev) {
    const label = el('span', 'device-name-cell');
    const id = el('code', 'badge badge-neutral mono', dev.short_id || dev.device_id.slice(-8) || '—');
    id.title = dev.device_id;
    label.append(el('span', '', dev.device_name || dev.device_id), id);
    return label;
  }

  function publishedText(dev) {
    const time = dev.last_published_at_ms;
    return `${t('published')} · ${time ? fmtDateTimeLocal(time) : t('neverPublished')}`;
  }

  function snapshotUsage(dev) {
    const cost = (Number(dev.total_cost_micro_usd || 0) / 1e6)
      .toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 6 });
    return `${Number(dev.total_requests || 0).toLocaleString()} ${t('requests')} · ${Number(dev.total_tokens || 0).toLocaleString()} Token · $${cost}`;
  }

  function eligible(dev, action) {
    if (!dev || dev.is_local) return false;
    if (action === 'restore_device') return dev.retired;
    return !dev.retired && (action !== 'claim_device' || dev.same_machine_candidate === true);
  }

  function submitDevice(action, dev) {
    if (pendingDevice) return;
    document.getElementById('device-action-error').classList.add('hidden');
    pendingDevice = { action, id: dev.device_id };
    renderDevices(uiState.snapshot);
    const confirm = document.getElementById('confirm-device');
    document.getElementById('cancel-device').setAttribute('data-i18n', 'dismiss');
    document.getElementById('cancel-device').textContent = t('dismiss');
    confirm.disabled = true;
    confirm.textContent = t('working');
    postToHost(action, { device_id: dev.device_id });
  }

  function deviceButton(action, dev, label = action) {
    const button = el('button', 'action-btn action-btn-sm', t(label));
    button.disabled = Boolean(pendingDevice);
    button.addEventListener('click', event => {
      event.stopPropagation();
      if (pendingDevice) return;
      if (action === 'restore_device') {
        submitDevice(action, dev);
        return;
      }
      const sync = uiState.config.folder_sync;
      confirmation = { action, id: dev.device_id, dir: sync.sync_dir, group: sync.group_id };
      const retiring = action === 'retire_device';
      document.getElementById('device-dialog-title').textContent = t(retiring ? 'retireTitle' : 'claimTitle');
      document.getElementById('device-dialog-target').replaceChildren(deviceLabel(dev));
      document.getElementById('device-dialog-published').textContent = publishedText(dev);
      const impact = document.getElementById('device-dialog-impact');
      impact.hidden = !retiring;
      impact.textContent = retiring ? `${t('deduction')} · ${snapshotUsage(dev)}` : '';
      document.getElementById('device-dialog-note').textContent = t(retiring ? 'retireNote' : 'claimNote');
      const confirm = document.getElementById('confirm-device');
      document.getElementById('cancel-device').setAttribute('data-i18n', 'cancel');
      document.getElementById('cancel-device').textContent = t('cancel');
      confirm.textContent = t(action);
      confirm.disabled = false;
      document.getElementById('device-dialog').showModal();
    });
    return button;
  }

  function renderDeviceGroups(devices, retired, syncEnabled) {
    const cards = document.getElementById('machine-candidates');
    cards.replaceChildren();
    for (const dev of devices.filter(dev => syncEnabled && eligible(dev, 'claim_device'))) {
      const card = el('div', 'device-entry device-candidate');
      const info = el('div');
      info.append(el('strong', '', t('candidate')), document.createTextNode(' · '),
        deviceLabel(dev), el('div', 'device-meta', publishedText(dev)));
      const actions = el('div', 'device-actions');
      actions.append(deviceButton('retire_device', dev, 'retireRecommended'), deviceButton('claim_device', dev));
      card.append(info, actions);
      cards.appendChild(card);
    }
    document.getElementById('retired-devices').classList.toggle('hidden', !retired.length);
    document.getElementById('retired-heading').textContent = t('retiredDevices')(retired.length);
    const list = document.getElementById('retired-list');
    list.replaceChildren();
    for (const dev of retired) {
      const row = el('div', 'device-entry');
      const info = el('div');
      info.append(deviceLabel(dev), el('div', 'device-meta', `${t('history')} · ${snapshotUsage(dev)}`));
      if (dev.empty_or_orphan_hint) info.appendChild(el('span', 'badge badge-warn', t('orphan')));
      row.appendChild(info);
      if (syncEnabled) row.appendChild(deviceButton('restore_device', dev));
      list.appendChild(row);
    }
  }

  function renderDevices(snap) {
    const syncCfg = uiState.config.folder_sync || {};
    const syncEnabled = Boolean(syncCfg.enabled && syncCfg.sync_dir);
    const all = Array.isArray(snap.devices) ? snap.devices : [];
    const devices = all.filter(d => !d.retired);
    const activeCount = snap.active_device_count ?? devices.filter(d => d.is_local || !d.empty_or_orphan_hint).length;
    renderRecovery(snap.config_recovery_notice);
    renderDeviceGroups(devices, all.filter(d => d.retired), syncEnabled && !syncCfg.webdav_connection);
    const pill = document.getElementById('sync-status-badge');

    if (syncEnabled) {
      if (snap.sync_error) {
        pill.className = 'badge badge-warn sync-pill';
        pill.textContent = `${t('statusError')} · ${activeCount} ${t('syncDevicesCount')}`;
        pill.title = snap.sync_error;
      } else {
        pill.className = 'badge badge-ok sync-pill';
        pill.textContent = `${syncCfg.webdav_connection ? t('webdavMode') : t('syncModeFolder')} · ${activeCount} ${t('syncDevicesCount')}`;
        pill.title = syncCfg.sync_dir || '';
      }
    } else {
      pill.className = 'badge badge-neutral sync-pill';
      pill.textContent = t('syncModeLocal');
      pill.title = '';
    }

    const errBanner = document.getElementById('sync-error-banner');
    if (snap.sync_error) {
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
      pubNode.textContent = `${t(syncCfg.webdav_connection ? 'driveConfirmed' : 'syncPublishedPrefix')}${fmtDateTimeLocal(snap.sync_last_published_at_ms)}`;
    } else {
      pubNode.textContent = '';
    }

    if (syncEnabled && syncCfg.webdav_connection && snap.drive_pending) {
      pubNode.textContent = [t('drivePending'), pubNode.textContent].filter(Boolean).join(' · ');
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
        uiState.accountId = null;
        if (isSelected) {
          uiState.deviceId = null;
        } else {
          uiState.deviceId = dev.is_local ? 'local' : dev.device_id;
        }
        postFilter();
        render();
      });

      const tdName = el('td');
      const nameWrap = deviceLabel(dev);
      if (dev.is_local) {
        nameWrap.appendChild(el('span', 'badge badge-codex', t('deviceLocalBadge')));
      }
      if (dev.empty_or_orphan_hint) nameWrap.appendChild(el('span', 'badge badge-warn', t('orphan')));
      if (syncEnabled && !syncCfg.webdav_connection && !dev.is_local) nameWrap.appendChild(deviceButton('retire_device', dev));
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

  function render() {
    document.documentElement.setAttribute('data-theme', uiState.config.theme === 'Light' ? 'light' : 'dark');
    document.documentElement.setAttribute('data-provider', uiState.provider);
    document.querySelectorAll('[data-i18n]').forEach(n => { n.textContent = t(n.getAttribute('data-i18n')); });

    document.querySelectorAll('[data-page]').forEach(b => {
      const on = b.getAttribute('data-page') === uiState.page;
      b.classList.toggle('active', on);
      b.setAttribute('aria-selected', String(on));
    });
    document.getElementById('page-overview').classList.toggle('hidden', uiState.page !== 'overview');
    document.getElementById('page-calendar').classList.toggle('hidden', uiState.page !== 'calendar');
    document.getElementById('global-range-group').classList.toggle('hidden', uiState.page === 'calendar');
    document.querySelectorAll('[data-filter]').forEach(b => b.classList.toggle('active', b.getAttribute('data-filter') === uiState.provider));
    document.querySelectorAll('[data-range]').forEach(b => b.classList.toggle('active', b.getAttribute('data-range') === uiState.range));
    document.querySelectorAll('[data-cfg-theme]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-theme') === uiState.config.theme));
    document.querySelectorAll('[data-cfg-lang]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-lang') === uiState.config.language));
    document.querySelectorAll('[data-cfg-taskbar-pos]').forEach(b => b.classList.toggle('active', b.getAttribute('data-cfg-taskbar-pos') === (uiState.config.taskbar_position || 'Right')));

    document.getElementById('cfg-opacity').value = String(uiState.config.overlay_opacity_pct);
    document.getElementById('cfg-opacity-val').textContent = `${uiState.config.overlay_opacity_pct}%`;
    document.getElementById('cfg-codex-enabled').checked = Boolean(uiState.config.codex?.enabled);
    document.getElementById('cfg-ag-enabled').checked = Boolean(uiState.config.antigravity?.enabled);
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
    renderTokenBar(m, snap.model_distribution);

    document.getElementById('kpi-cache-val').textContent = fmtPct(cacheRatio);
    document.getElementById('kpi-cache-bar').style.width = `${cacheRatio != null ? Math.round(cacheRatio * 100) : 0}%`;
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

    const reqCount = Number(m.request_count || 0);
    document.getElementById('kpi-reqs-val').textContent = reqCount.toLocaleString();
    document.getElementById('kpi-avg-req-val').textContent = reqCount > 0 ? fmtTokens(Math.round((m.total_tokens || 0) / reqCount)) : '—';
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
    if (uiState.page === 'overview') renderTrend(snap.daily_heatmap);
    else renderCalendar(snap.daily_heatmap);
    renderQuotas(snap.providers, snap);
    renderAccounts(snap);
    renderDevices(snap);
    renderModels(snap.model_distribution);
  }

  function renderUpdateStatus() {
    const st = uiState.updateStatus || {};
    const curVer = st.current_version ? `v${String(st.current_version).replace(/^v/i, '')}` : 'v1.7.0';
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
    document.querySelectorAll('[data-page]').forEach(btn => {
      btn.addEventListener('click', () => {
        const next = btn.getAttribute('data-page');
        if (next === uiState.page) return;
        uiState.page = next;
        hideTip();
        render();
      });
    });
    document.querySelectorAll('[data-trend-days]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.trendDays = Number(btn.dataset.trendDays) || 7;
        renderTrend(uiState.snapshot?.daily_heatmap);
      });
    });
    document.getElementById('cal-prev').addEventListener('click', () => {
      const d = new Date(uiState.calYear, uiState.calMonth - 1, 1);
      uiState.calYear = d.getFullYear();
      uiState.calMonth = d.getMonth();
      renderCalendar(uiState.snapshot?.daily_heatmap);
    });
    document.getElementById('cal-next').addEventListener('click', () => {
      const d = new Date(uiState.calYear, uiState.calMonth + 1, 1);
      uiState.calYear = d.getFullYear();
      uiState.calMonth = d.getMonth();
      renderCalendar(uiState.snapshot?.daily_heatmap);
    });
    document.getElementById('cal-today').addEventListener('click', () => {
      const now = new Date();
      uiState.calYear = now.getFullYear();
      uiState.calMonth = now.getMonth();
      uiState.calSelectedDate = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
      renderCalendar(uiState.snapshot?.daily_heatmap);
    });
    document.querySelectorAll('[data-layout]').forEach(button => {
      button.addEventListener('click', () => {
        trendLayout = button.dataset.layout;
        try { localStorage.setItem(layoutKey, trendLayout); } catch { /* Keep the session choice. */ }
        renderTrend(uiState.snapshot?.daily_heatmap);
      });
    });
    document.getElementById('dismiss-recovery').addEventListener('click', () => {
      dismissedNotice = uiState.snapshot?.config_recovery_notice;
      renderRecovery(dismissedNotice);
    });
    const accountDialog = document.getElementById('account-alias-dialog');
    accountDialog.addEventListener('close', () => { editingAccount = null; });
    document.getElementById('cancel-account-alias').addEventListener('click', () => accountDialog.close());
    document.getElementById('account-alias-form').addEventListener('submit', event => {
      event.preventDefault();
      if (!editingAccount) return;
      const input = document.getElementById('account-alias-input');
      const alias = input.value.trim();
      const valid = Array.from(alias).length <= 48 && !alias.includes('..')
        && /^[\p{L}\p{N} _().·（）-]*$/u.test(alias)
        && !/(?:acct|account|user)[_-]/i.test(alias);
      input.setAttribute('aria-invalid', String(!valid));
      document.getElementById('account-alias-error').classList.toggle('hidden', valid);
      if (!valid) {
        input.focus();
        return;
      }
      postToHost('rename_account', { account_id: editingAccount, alias });
      accountDialog.close();
    });
    document.getElementById('btn-account-all').addEventListener('click', () => {
      uiState.accountId = null;
      postFilter();
      render();
    });
    window.setInterval(updateAccountTimes, 15_000);
    const dialog = document.getElementById('device-dialog');
    document.getElementById('cancel-device').addEventListener('click', () => dialog.close());
    dialog.addEventListener('close', () => { confirmation = null; });
    dialog.addEventListener('click', event => {
      if (event.target !== dialog) return;
      const r = dialog.getBoundingClientRect();
      if (event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom) {
        dialog.close();
      }
    });
    document.getElementById('confirm-device').addEventListener('click', () => {
      if (!confirmation || pendingDevice) return;
      const { action, id, dir, group } = confirmation;
      const dev = uiState.snapshot?.devices.find(d => d.device_id === id);
      const sync = uiState.config.folder_sync;
      if (!sync.enabled || sync.sync_dir !== dir || sync.group_id !== group || !eligible(dev, action)) {
        dialog.close();
        showToast(t('deviceChanged'));
        return;
      }
      submitDevice(action, dev);
    });
    document.querySelectorAll('[data-filter]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.provider = btn.getAttribute('data-filter');
        const account = uiState.snapshot?.accounts?.find(a => a.account_id === uiState.accountId);
        if (uiState.provider !== 'all' && account?.provider !== uiState.provider) uiState.accountId = null;
        postFilter();
        render();
      });
    });

    document.querySelectorAll('[data-range]').forEach(btn => {
      btn.addEventListener('click', () => {
        uiState.range = btn.getAttribute('data-range');
        if (uiState.range === '7d') uiState.trendDays = 7;
        else if (uiState.range === '30d') uiState.trendDays = 30;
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
    document.getElementById('btn-connect-drive').addEventListener('click', () => postToHost('connect_drive'));
    document.getElementById('btn-pick-sync-dir').addEventListener('click', () => postToHost('pick_sync_folder'));
    document.getElementById('btn-check-update').addEventListener('click', () => postToHost('check_update'));
    document.getElementById('btn-apply-update').addEventListener('click', () => postToHost('apply_update'));
    document.getElementById('btn-open-repo').addEventListener('click', () => postToHost('open_repository'));

    document.getElementById('btn-refresh').addEventListener('click', () => {
      showToast(t('refreshing'));
      postToHost('refresh');
    });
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

    let resizeRaf = 0;
    window.addEventListener('resize', () => {
      if (resizeRaf || !uiState.snapshot || uiState.page !== 'overview') return;
      resizeRaf = requestAnimationFrame(() => {
        resizeRaf = 0;
        renderTrend(uiState.snapshot?.daily_heatmap);
      });
    });

    if (window.chrome && window.chrome.webview) {
      window.chrome.webview.addEventListener('message', event => {
        let msg = event.data;
        if (!msg || typeof msg !== 'object' || msg.protocol_version !== PROTOCOL_VERSION) return;
        if (msg.type === 'command_busy') {
          let rejected;
          try { rejected = JSON.parse(msg.request); } catch { return; }
          if (['refresh', 'sync_now', 'rename_account', 'archive_account', 'restore_account', 'delete_account']
              .includes(rejected?.command)) {
            showToast(t('hostBusy'));
            return;
          }
          if (!pendingDevice) return;
          msg = { type: 'device_result', action: rejected?.command, device_id: rejected?.payload?.device_id,
            ok: false, error: t('hostBusy') };
        }
        if (msg.type === 'snapshot' && msg.snapshot) {
          if (pendingDevice?.finished) pendingDevice = null;
          uiState.snapshot = msg.snapshot;
          uiState.deviceId = msg.snapshot.selected_device_id ?? null;
          uiState.accountId = msg.snapshot.selected_account_id ?? null;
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
        } else if (msg.type === 'device_result' && pendingDevice
            && msg.action === pendingDevice.action && msg.device_id === pendingDevice.id) {
          if (dialog.open) dialog.close();
          if (msg.ok) {
            pendingDevice.finished = true;
            showToast(t('deviceDone'));
          } else {
            pendingDevice = null;
            const error = document.getElementById('device-action-error');
            error.textContent = msg.error;
            error.classList.remove('hidden');
            renderDevices(uiState.snapshot);
          }
        } else if (msg.type === 'toast' && typeof msg.message === 'string') {
          showToast(msg.message);
        } else if (msg.type === 'update_status' && msg.status && typeof msg.status === 'object') {
          uiState.updateStatus = { ...uiState.updateStatus, ...msg.status };
          renderUpdateStatus();
        }
      });
    }
  }

  if (typeof module === 'object' && module.exports) {
    module.exports = { quotaGroups, antigravityQuota, periodLabel };
    return;
  }
  bindUi();
  render();
  postToHost('ready');
})();
