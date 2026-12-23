// Harness Plugin Directory UI (ChatGPT & Claude inspired)
(function () {
  const esc = (s) => window.DalangAuth.escapeHtml(s);

  const ui = {
    plugins: [],
    scope: 'all',
    kind: 'all',
    category: 'all',
    query: '',
    sort: 'popular',
    activePluginId: null,
  };

  const KIND_LABELS = {
    plugin: 'Plugin Suite',
    mcp: 'MCP Server',
    skill: 'Skill',
  };

  // Authentic multicolor brand SVG icons mirroring Claude's official Connectors & Plugins directory
  const BRAND_SVGS = {
    github: `<svg viewBox="0 0 24 24" fill="#F0F6FC" aria-hidden="true"><path d="M12 2C6.48 2 2 6.58 2 12.26c0 4.54 2.87 8.39 6.84 9.75.5.09.68-.22.68-.49 0-.24-.01-.88-.01-1.72-2.78.62-3.37-1.37-3.37-1.37-.45-1.18-1.11-1.5-1.11-1.5-.91-.64.07-.63.07-.63 1 .07 1.53 1.06 1.53 1.06.89 1.56 2.34 1.11 2.91.85.09-.66.35-1.11.63-1.37-2.22-.26-4.56-1.14-4.56-5.08 0-1.12.39-2.04 1.03-2.76-.1-.26-.45-1.31.1-2.72 0 0 .84-.27 2.75 1.05A9.3 9.3 0 0 1 12 6.84c.85 0 1.71.12 2.51.35 1.91-1.32 2.75-1.05 2.75-1.05.55 1.41.2 2.46.1 2.72.64.72 1.03 1.64 1.03 2.76 0 3.95-2.34 4.82-4.57 5.07.36.32.68.94.68 1.9 0 1.37-.01 2.48-.01 2.82 0 .27.18.59.69.49A10.26 10.26 0 0 0 22 12.26C22 6.58 17.52 2 12 2z"/></svg>`,
    google: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#EA4335" d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z"/><path fill="#4285F4" d="M23.49 12.27c0-.79-.07-1.54-.19-2.27H12v4.51h6.47c-.29 1.48-1.14 2.73-2.4 3.58v3h3.86c2.26-2.09 3.56-5.17 3.56-8.82z"/><path fill="#FBBC05" d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l2.85-2.22.81-.62z"/><path fill="#34A853" d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.86-3c-1.08.72-2.45 1.16-3.42 1.16-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z"/></svg>`,
    gmail: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#4285F4" d="M3 7.5v11A1.5 1.5 0 0 0 4.5 20H7V10.8L3 7.5z"/><path fill="#34A853" d="M21 7.5v11a1.5 1.5 0 0 1-1.5 1.5H17v-9.2l4-3.3z"/><path fill="#FBBC05" d="M17 10.8l4-3.3V6a2 2 0 0 0-3.25-1.56L17 5.05v5.75z"/><path fill="#EA4335" d="M7 10.8V5.05L12 9l5-3.95v5.75L12 14.8 7 10.8z"/><path fill="#C5221F" d="M3 6v1.5l4 3.3V5.05l-.75-.61A2 2 0 0 0 3 6z"/></svg>`,
    gcal: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="4" width="18" height="17" rx="3" fill="#4285F4"/><rect x="6" y="7" width="12" height="11" rx="1.5" fill="#FFFFFF"/><path fill="#34A853" d="M18 18v3h-3l3-3z"/><path fill="#FBBC05" d="M21 15v3a3 3 0 0 1-3 3v-3h3z"/><path fill="#EA4335" d="M18 4a3 3 0 0 1 3 3h-3V4z"/><text x="12" y="15.2" text-anchor="middle" font-family="sans-serif" font-size="8.2" font-weight="800" fill="#1A73E8">31</text></svg>`,
    gdrive: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#0F9D58" d="M8.5 3.5L2 14.8l3.3 5.7L11.8 9.2 8.5 3.5z"/><path fill="#F4B400" d="M15.5 3.5H8.5l6.5 11.3H22L15.5 3.5z"/><path fill="#4285F4" d="M8.7 14.8L5.3 20.5h13.4L22 14.8H8.7z"/></svg>`,
    vercel: `<svg viewBox="0 0 24 24" fill="#F8FAFC" aria-hidden="true"><path d="M12 3.5L22 20.5H2L12 3.5z"/></svg>`,
    supabase: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#3ECF8E" d="M13.6 2.7c.5-.65 1.54-.28 1.54.55v7.15h5.1c.76 0 1.18.88.7 1.48l-9.54 11.42c-.5.65-1.54.28-1.54-.55V15.6H4.76c-.76 0-1.18-.88-.7-1.48L13.6 2.7z"/><path fill="#24B47E" opacity=".85" d="M13.6 2.7c.5-.65 1.54-.28 1.54.55v7.15h-5.3L13.6 2.7z"/></svg>`,
    figma: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#F24E1E" d="M8.5 3h3.5v6H8.5a3 3 0 1 1 0-6z"/><path fill="#FF7262" d="M12 3h3.5a3 3 0 1 1 0 6H12V3z"/><path fill="#A259FF" d="M8.5 9H12v6H8.5a3 3 0 1 1 0-6z"/><path fill="#1ABCFE" d="M15.5 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6z"/><path fill="#0ACF83" d="M8.5 15H12v3a3 3 0 1 1-3.5-3z"/></svg>`,
    slack: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#E01E5A" d="M6.2 14.2a1.8 1.8 0 1 1-1.8-1.8h1.8v1.8zm.9 0a1.8 1.8 0 1 1 3.6 0v4.5a1.8 1.8 0 1 1-3.6 0v-4.5z"/><path fill="#36C5F0" d="M9.8 6.2a1.8 1.8 0 1 1 1.8-1.8v1.8H9.8zm0 .9a1.8 1.8 0 1 1 0 3.6H5.3a1.8 1.8 0 1 1 0-3.6h4.5z"/><path fill="#2EB67D" d="M17.8 9.8a1.8 1.8 0 1 1 1.8 1.8h-1.8V9.8zm-.9 0a1.8 1.8 0 1 1-3.6 0V5.3a1.8 1.8 0 1 1 3.6 0v4.5z"/><path fill="#ECB22E" d="M14.2 17.8a1.8 1.8 0 1 1-1.8 1.8v-1.8h1.8zm0-.9a1.8 1.8 0 1 1 0-3.6h4.5a1.8 1.8 0 1 1 0 3.6h-4.5z"/></svg>`,
    linear: `<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9.5" fill="#5E6AD2"/><path stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" d="M5.4 14.3L9.7 18.6M4.7 10.6L13.4 19.3M7.4 7.4L16.6 16.6"/></svg>`,
    atlassian: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#2684FF" d="M7.6 11.4c-.3-.4-.9-.3-1.1.1L3.1 18.6c-.2.5.1 1 .7 1h5.3c.4 0 .7-.2.9-.6 1.1-2.3.5-5.6-2.4-7.6z"/><path fill="#0052CC" d="M12.8 4.3c-.4-.6-1.3-.6-1.6.1-1.6 3.1-1.5 6.8.1 10l2.1 4.6c.2.4.5.6.9.6h5.3c.6 0 .9-.5.7-1L12.8 4.3z"/></svg>`,
    notion: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3.5" y="3.5" width="17" height="17" rx="3.5" fill="#F8FAFC"/><path fill="#111827" d="M8.2 16.8V7.6h2.1l3.6 5.4V7.6h2v9.2h-2l-3.7-5.5v5.5H8.2z"/></svg>`,
    canva: `<svg viewBox="0 0 24 24" aria-hidden="true"><defs><linearGradient id="canvaG" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#00C4CC"/><stop offset="100%" stop-color="#7D2AE8"/></linearGradient></defs><circle cx="12" cy="12" r="9.5" fill="url(#canvaG)"/><path fill="none" stroke="#FFFFFF" stroke-width="2.2" stroke-linecap="round" d="M15.3 9.1A4.4 4.4 0 1 0 15.1 15"/></svg>`,
    asana: `<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="7.5" r="3.4" fill="#F06A6A"/><circle cx="7.2" cy="15.8" r="3.4" fill="#F06A6A"/><circle cx="16.8" cy="15.8" r="3.4" fill="#F06A6A"/></svg>`,
    zapier: `<svg viewBox="0 0 24 24" aria-hidden="true"><path stroke="#FF4F00" stroke-width="2.6" stroke-linecap="round" d="M12 3.5v17M3.5 12h17M6 6l12 12M18 6L6 18"/><circle cx="12" cy="12" r="2.6" fill="#0C0E13"/></svg>`,
    intercom: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="4.5" fill="#286EFA"/><path stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" d="M7.5 8v5M10.5 7v6M13.5 7v6M16.5 8v5"/><path fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" d="M7.5 15.5c2.5 1.8 6.5 1.8 9 0"/></svg>`,
    hubspot: `<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="13.5" cy="12.5" r="4" fill="none" stroke="#FF7A59" stroke-width="2.2"/><circle cx="13.5" cy="5.5" r="1.8" fill="#FF7A59"/><circle cx="6.2" cy="16.8" r="2" fill="#FF7A59"/><circle cx="19" cy="17.5" r="1.5" fill="#FF7A59"/><path stroke="#FF7A59" stroke-width="2" stroke-linecap="round" d="M13.5 7.3v1.2M10.2 14.6L7.8 15.9M16.5 15.2l1.6 1.4"/></svg>`,
    paypal: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#003087" d="M7.5 19.5H5.2l2.1-13h5.4c2.8 0 4.5 1.3 4.1 3.8-.4 2.8-2.4 4.2-5.4 4.2H9l-.7 5z"/><path fill="#009CDE" d="M10.8 20.5H8.6l1.7-10.5h4.5c2.4 0 3.9 1.1 3.5 3.3-.4 2.4-2.1 3.6-4.7 3.6h-2l-.8 3.6z"/></svg>`,
    square: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3.5" y="3.5" width="17" height="17" rx="4" fill="none" stroke="#F8FAFC" stroke-width="2.4"/><rect x="9" y="9" width="6" height="6" rx="1.2" fill="#F8FAFC"/></svg>`,
    box: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="2.5" y="4.5" width="19" height="15" rx="3.5" fill="#0061D5"/><text x="12" y="15" text-anchor="middle" font-family="sans-serif" font-size="9.5" font-weight="800" fill="#FFFFFF">box</text></svg>`,
    monday: `<svg viewBox="0 0 24 24" aria-hidden="true"><path stroke="#FF3D57" stroke-width="3.2" stroke-linecap="round" d="M5.5 16.5L8.8 8.5"/><path stroke="#FFCB00" stroke-width="3.2" stroke-linecap="round" d="M11.2 16.5l3.3-8"/><circle cx="18.2" cy="15.8" r="2.2" fill="#00CA72"/></svg>`,
    miro: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="4" fill="#FFD02F"/><path fill="#050038" d="M16.8 6.5h-2l1.6 3.1-2.9-3.1h-2l1.7 3.7-3-3.7H8.2l1.8 4.4-2.8-4.4H5.6L8 17.5h2l-.6-5.2 2.4 5.2h2l-.6-5.7 2.5 5.7h2L16.8 6.5z"/></svg>`,
    datadog: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="4.5" fill="#632CA6"/><path fill="none" stroke="#FFFFFF" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" d="M7.5 15.5l2.5-5 2.5 3.2 2-4.7 2 6.5"/></svg>`,
    honeycomb: `<svg viewBox="0 0 24 24" aria-hidden="true"><polygon points="9,4 13,6.3 13,10.8 9,13 5,10.8 5,6.3" fill="#F5A623"/><polygon points="15.5,7.8 19.5,10 19.5,14.5 15.5,16.8 11.5,14.5 11.5,10" fill="#3B82F6"/><polygon points="9,11.5 13,13.8 13,18.3 9,20.5 5,18.3 5,13.8" fill="#10B981"/></svg>`,
    airtable: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#FCB400" d="M11.5 4.2L3.5 7.5l8 3.4 8.5-3.4-8.5-3.3z"/><path fill="#18BFFF" d="M12.5 12.2v7.6l8-3.4V8.8l-8 3.4z"/><path fill="#F82B60" d="M11.2 12.2L3.5 8.8v7.4l7.7 3.5v-7.5z"/></svg>`,
    sentry: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="none" stroke="#9B7BFF" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 4.2L20 18.2h-4.2M12 4.2L9.2 9.1c2.8 1.5 4.7 4.4 4.8 7.8v1.3H10.2M6.8 13.3L4 18.2h3.8"/></svg>`,
    stripe: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="4.5" fill="#635BFF"/><path fill="#FFFFFF" d="M11.1 9.6c0-.7.6-1 1.5-1 1.3 0 2.9.4 4.1 1.1V6.5c-1.3-.5-2.6-.8-4.1-.8-3.3 0-5.5 1.7-5.5 4.5 0 4.3 5.9 3.6 5.9 5.5 0 .8-.7 1.1-1.7 1.1-1.5 0-3.3-.6-4.7-1.4v3.3c1.6.7 3.2 1 4.7 1 3.4 0 5.7-1.7 5.7-4.6 0-4.6-5.9-3.8-5.9-5.5z"/></svg>`,
    cloudflare: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#F38020" d="M16.8 16.5H6.2a3.2 3.2 0 0 1-.5-6.35A4.8 4.8 0 0 1 15 9.2a3.6 3.6 0 0 1 1.8 7.3z"/><path fill="#FAAE40" d="M18.6 16.5h-2.4a2.4 2.4 0 0 0 .2-4.8h-.5a2.4 2.4 0 0 1 2.7 4.8z"/></svg>`,
    playwright: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#2EAD33" d="M4 6.5l8 2.2v6.6c0 3.2-2.7 5.4-5.6 4.5C4.8 19.3 4 17.7 4 15.8V6.5z"/><path fill="#E25A48" d="M20 5l-7.5 2v6.2c0 3 2.5 5 5.2 4.2 1.5-.4 2.3-1.9 2.3-3.7V5z"/></svg>`,
    context7: `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3.5" y="3.5" width="17" height="17" rx="4" fill="#10B981"/><path fill="none" stroke="#FFFFFF" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 9h8l-4 7"/></svg>`,
    postgres: `<svg viewBox="0 0 24 24" aria-hidden="true"><ellipse cx="12" cy="6.5" rx="7" ry="3" fill="#336791"/><path fill="#336791" opacity=".88" d="M5 6.5v5.5c0 1.66 3.13 3 7 3s7-1.34 7-3V6.5c0 1.66-3.13 3-7 3s-7-1.34-7-3z"/><path fill="#4F8CC9" d="M5 12v5.5c0 1.66 3.13 3 7 3s7-1.34 7-3V12c0 1.66-3.13 3-7 3s-7-1.34-7-3z"/></svg>`,
    obsidian: `<svg viewBox="0 0 24 24" aria-hidden="true"><polygon points="12 2.5 19 8 16.5 20.5 9 21.5 5 13" fill="#7C3AED"/><polygon points="12 2.5 19 8 9.8 12.5" fill="#A78BFA"/><polygon points="9.8 12.5 19 8 16.5 20.5" fill="#6D28D9"/></svg>`,
    security: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#EF6F6C" opacity=".22" d="M12 3l7 3v5c0 4.6-2.9 8.5-7 10-4.1-1.5-7-5.4-7-10V6l7-3z"/><path fill="none" stroke="#EF6F6C" stroke-width="1.9" stroke-linejoin="round" d="M12 3l7 3v5c0 4.6-2.9 8.5-7 10-4.1-1.5-7-5.4-7-10V6l7-3z"/><path fill="none" stroke="#FCA5A5" stroke-width="1.8" stroke-linecap="round" d="M9.5 12.2l1.8 1.8 3.5-3.8"/></svg>`,
    research: `<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.8" fill="none" stroke="#ECB062" stroke-width="2"/><path stroke="#D27248" stroke-width="2.2" stroke-linecap="round" d="M16.2 16.2L20.5 20.5"/><path stroke="#ECB062" stroke-width="1.8" stroke-linecap="round" d="M11 8v6M8 11h6"/></svg>`,
    rust: `<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="7.4" fill="none" stroke="#F97316" stroke-width="2.2" stroke-dasharray="3.2 2"/><circle cx="12" cy="12" r="3.4" fill="#F97316"/></svg>`,
    key: `<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="8.5" cy="14.5" r="4" fill="none" stroke="#ECB062" stroke-width="2"/><path stroke="#4285F4" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M11.4 11.6L19 4h-3.5M19 4v3.5M15.5 7.5l2 2"/></svg>`,
  };

  const PLUGIN_ICONS = {
    'github-workflow': BRAND_SVGS.github,
    'mcp-github': BRAND_SVGS.github,
    'google-workspace-suite': BRAND_SVGS.google,
    'mcp-gmail': BRAND_SVGS.gmail,
    'mcp-google-calendar': BRAND_SVGS.gcal,
    'mcp-google-drive': BRAND_SVGS.gdrive,
    'nextjs-vercel-suite': BRAND_SVGS.vercel,
    'mcp-vercel': BRAND_SVGS.vercel,
    'supabase-backend': BRAND_SVGS.supabase,
    'mcp-supabase': BRAND_SVGS.supabase,
    'frontend-design-studio': BRAND_SVGS.figma,
    'mcp-figma': BRAND_SVGS.figma,
    'product-pm-suite': BRAND_SVGS.linear,
    'mcp-linear': BRAND_SVGS.linear,
    'web-qa-suite': BRAND_SVGS.playwright,
    'mcp-playwright': BRAND_SVGS.playwright,
    'cloudflare-stack': BRAND_SVGS.cloudflare,
    'mcp-cloudflare': BRAND_SVGS.cloudflare,
    'security-hardening': BRAND_SVGS.security,
    'deep-research-pro': BRAND_SVGS.research,
    'mcp-atlassian': BRAND_SVGS.atlassian,
    'mcp-notion': BRAND_SVGS.notion,
    'mcp-canva': BRAND_SVGS.canva,
    'mcp-slack': BRAND_SVGS.slack,
    'mcp-sentry': BRAND_SVGS.sentry,
    'mcp-asana': BRAND_SVGS.asana,
    'mcp-zapier': BRAND_SVGS.zapier,
    'mcp-intercom': BRAND_SVGS.intercom,
    'mcp-hubspot': BRAND_SVGS.hubspot,
    'mcp-paypal': BRAND_SVGS.paypal,
    'mcp-square': BRAND_SVGS.square,
    'mcp-box': BRAND_SVGS.box,
    'mcp-monday': BRAND_SVGS.monday,
    'mcp-miro': BRAND_SVGS.miro,
    'mcp-datadog': BRAND_SVGS.datadog,
    'mcp-honeycomb': BRAND_SVGS.honeycomb,
    'mcp-airtable': BRAND_SVGS.airtable,
    'mcp-context7': BRAND_SVGS.context7,
    'mcp-postgres': BRAND_SVGS.postgres,
    'mcp-stripe': BRAND_SVGS.stripe,
    'mcp-obsidian': BRAND_SVGS.obsidian,
    'skill-google-workspace-oauth': BRAND_SVGS.key,
    'skill-rust-clean-code': BRAND_SVGS.rust,
  };

  const KIND_FALLBACK_ICONS = {
    plugin: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 2l8 4.5v9L12 20l-8-4.5v-9L12 2z"/><path d="M12 11l8-4.5M12 11v9M12 11L4 6.5"/></svg>`,
    mcp: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="6" rx="2"/><rect x="3" y="14" width="18" height="6" rx="2"/><circle cx="7" cy="7" r="1" fill="currentColor"/><circle cx="7" cy="17" r="1" fill="currentColor"/></svg>`,
    skill: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3l2.4 5.8L20.5 10l-4.7 4 1.5 6L12 16.8 6.7 20l1.5-6-4.7-4 6.1-1.2L12 3z"/></svg>`,
  };

  function renderPluginIconSvg(item) {
    return PLUGIN_ICONS[item.id] || KIND_FALLBACK_ICONS[item.kind] || KIND_FALLBACK_ICONS.plugin;
  }

  let toastTimer = null;
  function showToast(msg, isError = false) {
    const el = document.getElementById('toast');
    if (!el) return;
    el.textContent = msg;
    el.classList.toggle('is-error', isError);
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      el.hidden = true;
    }, 3000);
  }

  function clearCliTokenUi() {
    const cmdEl = document.getElementById('cli-token-cmd');
    const wrapEl = document.getElementById('cli-token-wrap');
    if (cmdEl) cmdEl.textContent = '';
    if (wrapEl) wrapEl.hidden = true;
  }

  function closeModal(id) {
    const el = document.getElementById(id);
    if (el) el.hidden = true;
    if (id === 'plugin-modal') ui.activePluginId = null;
    if (id === 'export-modal') clearCliTokenUi();
  }

  async function apiJson(url, opts = {}) {
    const res = await fetch(url, {
      credentials: 'same-origin',
      ...opts,
      headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) {
      const err = new Error(data.error || `HTTP ${res.status}`);
      err.status = res.status;
      throw err;
    }
    return data;
  }

  async function loadPlugins() {
    try {
      const data = await apiJson('/api/plugins', { method: 'GET' });
      ui.plugins = data.plugins || [];
      renderCategoryChips();
      renderDirectory();
      if (ui.activePluginId) {
        const current = ui.plugins.find((p) => p.id === ui.activePluginId);
        if (current) openPluginModal(current);
        else closeModal('plugin-modal');
      }
    } catch (err) {
      document.getElementById('catalog-count').textContent = 'Gagal memuat direktori plugin.';
      showToast(err.message, true);
    }
  }

  function renderCategoryChips() {
    const wrap = document.getElementById('category-filters');
    if (!wrap) return;
    const cats = Array.from(new Set(ui.plugins.map((p) => p.category))).sort();
    wrap.innerHTML =
      `<button type="button" class="filter-chip ${ui.category === 'all' ? 'is-active' : ''}" data-cat="all">Semua Kategori</button>` +
      cats
        .map(
          (c) =>
            `<button type="button" class="filter-chip ${ui.category === c ? 'is-active' : ''}" data-cat="${esc(c)}">${esc(c)}</button>`
        )
        .join('');
    wrap.querySelectorAll('[data-cat]').forEach((btn) => {
      btn.addEventListener('click', () => {
        ui.category = btn.getAttribute('data-cat') || 'all';
        renderCategoryChips();
        renderDirectory();
      });
    });
  }

  function filteredPlugins() {
    const q = ui.query.trim().toLowerCase();
    const list = ui.plugins.filter((p) => {
      if (ui.scope === 'popular' && !p.popular) return false;
      if (ui.scope === 'oauth' && !p.oauth) return false;
      if (ui.scope === 'installed' && !p.installed) return false;
      if (ui.scope === 'personal' && !p.personal) return false;
      if (ui.kind !== 'all' && p.kind !== ui.kind) return false;
      if (ui.category !== 'all' && p.category !== ui.category) return false;
      if (q) {
        const hay = `${p.name} ${p.summary} ${p.description} ${p.category} ${p.author} ${p.kind} ${
          p.oauth ? p.oauth.provider_id + ' oauth' : ''
        }`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    const byName = (a, b) => String(a.name).localeCompare(String(b.name), 'id', { sensitivity: 'base' });
    const kindRank = { plugin: 0, mcp: 1, skill: 2 };
    const sorted = list.slice();
    if (ui.sort === 'name') {
      sorted.sort(byName);
    } else if (ui.sort === 'kind') {
      sorted.sort((a, b) => (kindRank[a.kind] ?? 9) - (kindRank[b.kind] ?? 9) || byName(a, b));
    } else if (ui.sort === 'installed') {
      sorted.sort((a, b) => Number(Boolean(b.installed)) - Number(Boolean(a.installed)) || byName(a, b));
    } else if (ui.sort === 'popular') {
      sorted.sort(
        (a, b) =>
          Number(Boolean(b.popular)) - Number(Boolean(a.popular)) ||
          Number(Boolean(b.official)) - Number(Boolean(a.official)) ||
          byName(a, b)
      );
    }
    return sorted;
  }

  function renderDirectory() {
    const grid = document.getElementById('plugin-grid');
    const empty = document.getElementById('empty-state');
    const countEl = document.getElementById('catalog-count');
    const badgeEl = document.getElementById('installed-badge');
    const wsEl = document.getElementById('workspace-status');

    const installedCount = ui.plugins.filter((p) => p.installed).length;
    if (badgeEl) badgeEl.textContent = String(installedCount);

    const user = window.DalangAuth.getUser();
    if (wsEl) {
      wsEl.innerHTML = user
        ? `Workspace: <strong>${esc(user.email)}</strong> · ${installedCount} terpasang`
        : 'Masuk untuk menyimpan plugin & status OAuth ke akun Anda';
    }

    const list = filteredPlugins();
    const officialCount = ui.plugins.filter((p) => p.official).length;
    countEl.textContent = `Menampilkan ${list.length} dari ${ui.plugins.length} ekstensi · ${officialCount} official`;

    if (list.length === 0) {
      grid.innerHTML = '';
      empty.hidden = false;
      return;
    }
    empty.hidden = true;

    grid.innerHTML = list
      .map((p, idx) => {
        const statusBadge = p.installed
          ? p.oauth && p.oauth_connected
            ? '<span class="p-badge p-badge-muted">Label Akun</span>'
            : p.enabled
              ? '<span class="p-badge p-badge-green">Terpasang</span>'
              : '<span class="p-badge p-badge-muted">Nonaktif</span>'
          : p.oauth
            ? '<span class="p-badge p-badge-gold">OAuth 2.0</span>'
            : p.personal
              ? '<span class="p-badge p-badge-muted">Pribadi</span>'
              : '';

        const actionLabel = p.installed
          ? p.oauth && !p.oauth_connected
            ? 'Hubungkan'
            : 'Kelola'
          : 'Pasang';
        const actionClass = p.installed ? 'btn-ghost' : 'btn-primary';
        const delayMs = Math.min(idx, 10) * 38;

        return `
          <article class="plugin-card plugin-card-enter" style="--stagger:${delayMs}ms" data-plugin-id="${esc(p.id)}" tabindex="0">
            <div class="plugin-card-head">
              <div class="plugin-icon" style="--icon-accent:${esc(p.accent || '#d27248')}">${renderPluginIconSvg(p)}</div>
              <div class="plugin-head-meta">
                <div class="plugin-title-row">
                  <h3>${esc(p.name)}</h3>
                  ${statusBadge}
                </div>
                <span class="plugin-author">${esc(p.author)}${p.official ? ' · Official' : ''}</span>
              </div>
            </div>
            <p class="plugin-summary">${esc(p.summary)}</p>
            <div class="plugin-card-foot">
              <div class="plugin-tags">
                <span class="p-tag">${esc(KIND_LABELS[p.kind] || p.kind)}</span>
                <span class="p-tag">${esc(p.category)}</span>
              </div>
              <button type="button" class="btn ${actionClass} btn-xs" data-quick-action="${esc(p.id)}">${actionLabel}</button>
            </div>
          </article>
        `;
      })
      .join('');

    grid.querySelectorAll('.plugin-card').forEach((card) => {
      const pid = card.getAttribute('data-plugin-id');
      card.addEventListener('mousemove', (ev) => {
        const rect = card.getBoundingClientRect();
        card.style.setProperty('--mx', `${ev.clientX - rect.left}px`);
        card.style.setProperty('--my', `${ev.clientY - rect.top}px`);
      });
      card.addEventListener('click', (ev) => {
        if (ev.target.closest('[data-quick-action]')) return;
        const item = ui.plugins.find((p) => p.id === pid);
        if (item) openPluginModal(item);
      });
      card.addEventListener('keydown', (ev) => {
        if (ev.target.closest('[data-quick-action]')) return;
        if (ev.key === 'Enter' || ev.key === ' ') {
          ev.preventDefault();
          const item = ui.plugins.find((p) => p.id === pid);
          if (item) openPluginModal(item);
        }
      });
    });

    grid.querySelectorAll('[data-quick-action]').forEach((btn) => {
      btn.addEventListener('click', (ev) => {
        ev.stopPropagation();
        const pid = btn.getAttribute('data-quick-action');
        const item = ui.plugins.find((p) => p.id === pid);
        if (!item) return;
        if (item.installed) {
          openPluginModal(item);
        } else {
          installPlugin(item);
        }
      });
    });
  }

  function requireAuth(actionFn) {
    if (window.DalangAuth.getUser()) {
      actionFn();
      return;
    }
    window.DalangAuth.openAuthModal('login', () => {
      loadPlugins().then(actionFn);
    });
  }

  async function installPlugin(item) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/install', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id }),
        });
        showToast(`"${item.name}" berhasil dipasang ke akun Anda.`);
        await loadPlugins();
        if (item.oauth) {
          const updated = ui.plugins.find((p) => p.id === item.id);
          if (updated) openPluginModal(updated);
        }
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function togglePlugin(item, enabled) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/toggle', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id, enabled }),
        });
        showToast(`"${item.name}" ${enabled ? 'diaktifkan' : 'dinonaktifkan'}.`);
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function connectOAuth(item, accountLabel) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/connect', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id, account_label: accountLabel }),
        });
        showToast(`Label akun "${item.name}" disimpan (login OAuth penuh tetap dijalankan di CLI).`);
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function disconnectOAuth(item) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/disconnect', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id }),
        });
        showToast(`Label akun "${item.name}" dihapus.`);
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function uninstallPlugin(item) {
    requireAuth(async () => {
      try {
        await apiJson(`/api/plugins/${encodeURIComponent(item.id)}`, { method: 'DELETE' });
        showToast(`"${item.name}" dihapus dari akun Anda.`);
        closeModal('plugin-modal');
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  function openPluginModal(item) {
    ui.activePluginId = item.id;
    const modal = document.getElementById('plugin-modal');
    const iconEl = document.getElementById('pm-icon');
    iconEl.innerHTML = renderPluginIconSvg(item);
    iconEl.style.setProperty('--icon-accent', item.accent || '#d27248');

    const badges = [
      `<span class="p-tag">${esc(KIND_LABELS[item.kind] || item.kind)}</span>`,
      `<span class="p-tag">${esc(item.category)}</span>`,
    ];
    if (item.official) badges.push('<span class="p-badge p-badge-gold">Official</span>');
    if (item.personal) badges.push('<span class="p-badge p-badge-muted">Pribadi</span>');
    if (item.oauth) {
      badges.push(
        item.oauth_connected
          ? '<span class="p-badge p-badge-muted">Label Akun Tersimpan</span>'
          : '<span class="p-badge p-badge-gold">OAuth 2.0 + PKCE</span>'
      );
    }
    document.getElementById('pm-badges').innerHTML = badges.join('');
    document.getElementById('pm-title').textContent = item.name;
    document.getElementById('pm-author').textContent = `Oleh ${item.author}`;
    document.getElementById('pm-desc').textContent = item.description || item.summary;
    document.getElementById('pm-transport').textContent = item.transport;
    document.getElementById('pm-auth').textContent = item.oauth
      ? `${item.oauth.flow} (${item.oauth.provider_id})`
      : 'Tanpa OAuth / Env Lokal';
    document.getElementById('pm-cli-hint').textContent = item.cli_hint;

    // Components
    const comps = [];
    (item.components?.mcps || []).forEach((m) => comps.push(`<span class="pm-chip">MCP: ${esc(m)}</span>`));
    (item.components?.skills || []).forEach((s) => comps.push(`<span class="pm-chip">Skill: ${esc(s)}</span>`));
    const compWrap = document.getElementById('pm-components-wrap');
    compWrap.hidden = comps.length === 0;
    document.getElementById('pm-components').innerHTML = comps.join('');

    // Scopes
    const scopesWrap = document.getElementById('pm-scopes-wrap');
    if (item.oauth && item.oauth.scopes?.length) {
      scopesWrap.hidden = false;
      document.getElementById('pm-scopes').innerHTML = item.oauth.scopes
        .map((sc) => `<span class="pm-chip pm-chip-mono">${esc(sc)}</span>`)
        .join('');
    } else {
      scopesWrap.hidden = true;
    }

    // OAuth connect box
    const oauthBox = document.getElementById('pm-oauth-box');
    if (item.oauth) {
      oauthBox.hidden = false;
      const accInput = document.getElementById('pm-oauth-account');
      const oauthBtn = document.getElementById('pm-oauth-btn');
      if (item.oauth_connected) {
        document.getElementById('pm-oauth-title').textContent = `Label Akun (${item.oauth.provider_id})`;
        document.getElementById('pm-oauth-sub').textContent = `Label akun tersimpan: ${item.connected_account || 'Aktif'}. Ini bukan koneksi OAuth sungguhan — untuk login OAuth PKCE penuh, jalankan /sync lalu tekan Ctrl+L di TUI Harness.`;
        accInput.hidden = true;
        oauthBtn.textContent = 'Hapus Label';
        oauthBtn.className = 'btn btn-danger btn-sm';
        oauthBtn.onclick = () => disconnectOAuth(item);
      } else {
        document.getElementById('pm-oauth-title').textContent = `Tautkan Akun ${item.oauth.provider_id}`;
        document.getElementById('pm-oauth-sub').textContent =
          'Catat label akun di workspace web; alur login OAuth PKCE sesungguhnya dijalankan di dalam CLI Harness saat /sync.';
        accInput.hidden = false;
        accInput.value = window.DalangAuth.getUser()?.email || '';
        oauthBtn.textContent = 'Tautkan Label';
        oauthBtn.className = 'btn btn-primary btn-sm';
        oauthBtn.onclick = () => connectOAuth(item, accInput.value.trim());
      }
    } else {
      oauthBox.hidden = true;
    }

    // Footer controls
    const toggleWrap = document.getElementById('pm-toggle-wrap');
    const toggleInput = document.getElementById('pm-enabled-toggle');
    const toggleLabel = document.getElementById('pm-toggle-label');
    const uninstallBtn = document.getElementById('pm-uninstall-btn');
    const installBtn = document.getElementById('pm-install-btn');

    if (item.installed) {
      toggleWrap.hidden = false;
      toggleInput.checked = Boolean(item.enabled);
      toggleLabel.textContent = item.enabled ? 'Aktif' : 'Nonaktif';
      toggleInput.onchange = () => togglePlugin(item, toggleInput.checked);
      uninstallBtn.hidden = false;
      uninstallBtn.onclick = () => uninstallPlugin(item);
      installBtn.hidden = true;
    } else {
      toggleWrap.hidden = true;
      uninstallBtn.hidden = true;
      installBtn.hidden = false;
      installBtn.textContent = 'Pasang Plugin';
      installBtn.onclick = () => installPlugin(item);
    }

    document.getElementById('pm-copy-cli').onclick = async () => {
      try {
        await navigator.clipboard.writeText(item.cli_hint);
        showToast('Perintah CLI disalin.');
      } catch {
        showToast('Gagal menyalin.', true);
      }
    };

    modal.hidden = false;
  }

  // Wire scope tabs
  document.querySelectorAll('.dir-scope-tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      ui.scope = tab.getAttribute('data-scope') || 'all';
      document.querySelectorAll('.dir-scope-tab').forEach((t) => t.classList.remove('is-active'));
      tab.classList.add('is-active');
      renderDirectory();
    });
  });

  // Wire type filters
  document.querySelectorAll('#type-filters [data-kind]').forEach((chip) => {
    chip.addEventListener('click', () => {
      ui.kind = chip.getAttribute('data-kind') || 'all';
      document.querySelectorAll('#type-filters [data-kind]').forEach((c) => c.classList.remove('is-active'));
      chip.classList.add('is-active');
      renderDirectory();
    });
  });

  // Wire search + '/' shortcut
  const searchInput = document.getElementById('plugin-search');
  if (searchInput) {
    searchInput.addEventListener('input', () => {
      ui.query = searchInput.value;
      renderDirectory();
    });
  }
  const sortSelect = document.getElementById('plugin-sort');
  if (sortSelect) {
    sortSelect.addEventListener('change', () => {
      ui.sort = sortSelect.value || 'popular';
      renderDirectory();
    });
  }
  document.addEventListener('keydown', (ev) => {
    if (
      ev.key === '/' &&
      document.activeElement?.tagName !== 'INPUT' &&
      document.activeElement?.tagName !== 'TEXTAREA' &&
      document.activeElement?.tagName !== 'SELECT'
    ) {
      ev.preventDefault();
      searchInput?.focus();
    }
    if (ev.key === 'Escape') {
      closeModal('plugin-modal');
      closeModal('custom-modal');
      closeModal('export-modal');
    }
  });

  // Reset filters
  document.getElementById('btn-reset-filters')?.addEventListener('click', () => {
    ui.scope = 'all';
    ui.kind = 'all';
    ui.category = 'all';
    ui.query = '';
    ui.sort = 'popular';
    if (searchInput) searchInput.value = '';
    if (sortSelect) sortSelect.value = 'popular';
    document.querySelectorAll('.dir-scope-tab').forEach((t) => t.classList.toggle('is-active', t.getAttribute('data-scope') === 'all'));
    document.querySelectorAll('#type-filters [data-kind]').forEach((c) => c.classList.toggle('is-active', c.getAttribute('data-kind') === 'all'));
    renderCategoryChips();
    renderDirectory();
  });

  // Close modal buttons & backdrop clicks
  document.querySelectorAll('[data-close-modal]').forEach((btn) => {
    btn.addEventListener('click', () => closeModal(btn.getAttribute('data-close-modal')));
  });
  ['plugin-modal', 'custom-modal', 'export-modal'].forEach((id) => {
    const el = document.getElementById(id);
    if (el) {
      el.addEventListener('click', (ev) => {
        if (ev.target === el) closeModal(id);
      });
    }
  });

  // Custom plugin creation
  document.getElementById('btn-new-custom')?.addEventListener('click', () => {
    requireAuth(() => {
      document.getElementById('cp-error').hidden = true;
      document.getElementById('custom-modal').hidden = false;
      document.getElementById('cp-name').focus();
    });
  });

  document.getElementById('custom-plugin-form')?.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const errEl = document.getElementById('cp-error');
    const submitBtn = document.getElementById('cp-submit');
    errEl.hidden = true;
    submitBtn.disabled = true;

    const payload = {
      name: document.getElementById('cp-name').value.trim(),
      kind: document.getElementById('cp-kind').value,
      category: document.getElementById('cp-category').value,
      transport: document.getElementById('cp-transport').value,
      oauth_provider: document.getElementById('cp-oauth').value.trim(),
      endpoint: document.getElementById('cp-endpoint').value.trim(),
      summary: document.getElementById('cp-summary').value.trim(),
    };

    try {
      await apiJson('/api/plugins/custom', {
        method: 'POST',
        body: JSON.stringify(payload),
      });
      ev.target.reset();
      closeModal('custom-modal');
      showToast(`Plugin pribadi "${payload.name}" ditambahkan & dipasang.`);
      await loadPlugins();
    } catch (err) {
      errEl.textContent = err.message;
      errEl.hidden = false;
    } finally {
      submitBtn.disabled = false;
    }
  });

  // Export config
  document.getElementById('btn-export-plugins')?.addEventListener('click', () => {
    requireAuth(async () => {
      try {
        const data = await apiJson('/api/plugins/export', { method: 'GET' });
        document.getElementById('export-json').textContent = JSON.stringify(data, null, 2);
        document.getElementById('export-modal').hidden = false;
      } catch (err) {
        showToast(err.message, true);
      }
    });
  });

  document.getElementById('btn-copy-export')?.addEventListener('click', async () => {
    const txt = document.getElementById('export-json').textContent || '';
    try {
      await navigator.clipboard.writeText(txt);
      showToast('Konfigurasi JSON disalin ke clipboard.');
    } catch {
      showToast('Gagal menyalin JSON.', true);
    }
  });

  document.getElementById('btn-gen-cli-token')?.addEventListener('click', async () => {
    try {
      const data = await apiJson('/api/auth/cli-token', { method: 'POST', body: '{}' });
      const isWindows = /Win/i.test(navigator.platform || navigator.userAgent || '');
      const loginCmd =
        isWindows && data.login_command_powershell ? data.login_command_powershell : data.login_command;
      const cmd = `${loginCmd}\n${data.sync_command}`;
      document.getElementById('cli-token-cmd').textContent = cmd;
      document.getElementById('cli-token-wrap').hidden = false;
      showToast('Token CLI siap disalin (berlaku 30 hari).');
    } catch (err) {
      showToast(err.message, true);
    }
  });

  document.getElementById('btn-copy-cli-token')?.addEventListener('click', async () => {
    const txt = document.getElementById('cli-token-cmd').textContent || '';
    try {
      await navigator.clipboard.writeText(txt);
      showToast('Perintah sinkronisasi CLI disalin.');
    } catch {
      showToast('Gagal menyalin perintah CLI.', true);
    }
  });

  // Reload catalog whenever user logs in or logs out
  window.addEventListener('harness:auth-changed', () => {
    clearCliTokenUi();
    loadPlugins();
  });

  loadPlugins();
})();
