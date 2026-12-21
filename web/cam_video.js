// Opt-in live video overlay for the camera viewer, driven by src/cam_video.rs.
(() => {
  const HLS_JS = "https://cdn.jsdelivr.net/npm/hls.js@1.6.19/dist/hls.min.js";
  const HLS_JS_SRI = "sha384-eIepVstlIv9sSqP0mAsB37yZCJzcs0Y9qhxne7qDj9mO6EneOgR3uvZy28Xn6XqH";
  const HLS_URL =
    /^https:\/\/wzmedia\.dot\.ca\.gov\/D\d{1,2}\/(?:[\w&-][\w.&-]*\/)*[\w&-][\w.&-]*\.stream\/playlist\.m3u8$/;
  const YOUTUBE_ID = /^[A-Za-z0-9_-]{11}$/;

  let session = null; // { key, root, video, frame, hls }
  let blocked = false; // Wallpaper hosts never play video.
  let library = null;

  function loadHlsJs() {
    if (window.Hls) return Promise.resolve(window.Hls);
    library ??= new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = HLS_JS;
      script.integrity = HLS_JS_SRI;
      script.crossOrigin = "anonymous";
      script.onload = () => resolve(window.Hls);
      script.onerror = () => {
        library = null;
        script.remove();
        reject(new Error("hls.js failed to load"));
      };
      document.head.append(script);
    });
    return library;
  }

  function element(tag, css, parent) {
    const node = document.createElement(tag);
    node.style.cssText = css;
    parent.append(node);
    return node;
  }

  function stop(key) {
    if (!session || (key !== undefined && session.key !== key)) return;
    const { root, video, frame, hls } = session;
    session = null;
    hls?.destroy();
    if (video) {
      video.pause();
      video.removeAttribute("src");
      video.load();
    }
    if (frame) frame.src = "about:blank";
    root.remove();
  }

  function start(key, title, hlsUrl, youtube) {
    stop();
    const useHls = HLS_URL.test(hlsUrl) ||
      /^https:\/\/video\.iowadot\.gov\/hls\/(?:[\w-][\w.-]*\/)+playlist\.m3u8$/.test(hlsUrl);
    if (blocked || document.hidden || (!useHls && !YOUTUBE_ID.test(youtube))) return false;

    const root = element(
      "div",
      "position:fixed;z-index:20;right:12px;bottom:12px;box-sizing:border-box;" +
        "width:min(520px,calc(100vw - 24px),calc((100vh - 72px) * 16 / 9));" +
        "background:#040e08;border:1px solid #38ff8a;box-shadow:0 0 28px rgba(0,0,0,.75);" +
        "color:#38ff8a;font:12px ui-monospace,Consolas,monospace",
      document.body
    );
    root.setAttribute("role", "dialog");
    root.setAttribute("aria-label", "Live camera video");

    const bar = element("div", "display:flex;align-items:center;gap:8px;padding:4px 4px 4px 8px", root);
    element("span", "flex:1;overflow:hidden;white-space:nowrap;text-overflow:ellipsis", bar).textContent = title;
    const close = element(
      "button",
      "min-width:44px;min-height:32px;cursor:pointer;background:none;color:inherit;border:1px solid currentColor",
      bar
    );
    close.type = "button";
    close.textContent = "✕";
    close.setAttribute("aria-label", "Close video");
    close.onclick = () => stop(key);

    const stage = element("div", "position:relative;width:100%;aspect-ratio:16/9;background:#000", root);
    if (!useHls) stage.style.minHeight = "200px";
    const current = (session = { key, root, video: null, frame: null, hls: null });
    const fail = () => {
      if (session !== current) return;
      current.hls?.destroy();
      current.hls = null;
      element(
        "div",
        "position:absolute;inset:0;display:grid;place-items:center;background:#000;color:#ffb22c",
        stage
      ).textContent = "Live stream unavailable";
    };
    const fill = "position:absolute;inset:0;width:100%;height:100%;border:0";

    if (!useHls) {
      const frame = element("iframe", fill, stage);
      frame.allow = "accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share; fullscreen";
      frame.allowFullscreen = true;
      frame.referrerPolicy = "strict-origin-when-cross-origin";
      frame.title = title;
      frame.src = `https://www.youtube.com/embed/${youtube}?autoplay=1&mute=1&playsinline=1&rel=0&modestbranding=1`;
      current.frame = frame;
      return true;
    }

    const video = element("video", fill, stage);
    video.muted = true; // Required for autoplay outside a direct user gesture.
    video.autoplay = true;
    video.controls = true;
    video.playsInline = true;
    current.video = video;

    if (video.canPlayType("application/vnd.apple.mpegurl")) {
      video.onerror = fail;
      video.src = hlsUrl;
      return true;
    }
    loadHlsJs().then((Hls) => {
      // Closed or replaced while the library was loading.
      if (session !== current) return;
      if (!Hls?.isSupported()) return fail();
      const hls = new Hls();
      current.hls = hls;
      hls.on(Hls.Events.ERROR, (_event, data) => {
        if (data.fatal) fail();
      });
      hls.loadSource(hlsUrl);
      hls.attachMedia(video);
    }, fail);
    return true;
  }

  // A hidden tab stops rendering, so Rust cannot notice deselection there.
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stop();
  });
  window.addEventListener("pagehide", () => stop());
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape") stop();
  });

  window.terraCamVideo = {
    start,
    stop,
    isActive: (key) => session?.key === key,
    theme(accent, background) {
      if (!session) return;
      const style = session.root.style;
      style.color = style.borderColor = accent;
      style.backgroundColor = background;
    },
    block() {
      blocked = true;
      stop();
    },
  };
})();
