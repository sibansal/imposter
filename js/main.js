/* ==========================================================================
   Imposter landing page
   Header state, mobile nav, screenshot tabs, copy-to-clipboard, card tilt
   ========================================================================== */

document.addEventListener('DOMContentLoaded', () => {
  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  // 1. Header scroll effect
  const header = document.querySelector('.site-header');
  const onScroll = () => header?.classList.toggle('scrolled', window.scrollY > 20);
  window.addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  // 2. Mobile menu toggle
  const mobileToggle = document.querySelector('.mobile-toggle');
  const navLinks = document.querySelector('.nav-links');
  if (mobileToggle && navLinks) {
    mobileToggle.addEventListener('click', () => {
      const isOpen = navLinks.classList.toggle('open');
      mobileToggle.setAttribute('aria-expanded', isOpen ? 'true' : 'false');
    });
    navLinks.querySelectorAll('a').forEach(a =>
      a.addEventListener('click', () => {
        navLinks.classList.remove('open');
        mobileToggle.setAttribute('aria-expanded', 'false');
      })
    );
  }

  // 3. Screenshot showcase tabs
  const screenshots = {
    overview: {
      src: 'assets/screenshot-overview.jpg',
      alt: 'Imposter Overview: disk used, safe to clean, category breakdown and deletion risk',
      title: 'Imposter — Overview',
      badge: 'Disk scan',
      caption: 'Disk used, what is safe to clean, where your space goes and the biggest quick wins.'
    },
    categories: {
      src: 'assets/screenshot-categories.jpg',
      alt: 'Imposter Categories view showing Docker and virtual machine items with risk badges',
      title: 'Imposter — Categories',
      badge: '24 categories',
      caption: 'Every item sorted by what it is, with what happens if you delete it.'
    },
    spacemap: {
      src: 'assets/screenshot-spacemap.jpg',
      alt: 'Imposter Space Map: a zoomable treemap of the home folder coloured by category',
      title: 'Imposter — Space Map',
      badge: 'Treemap',
      caption: 'A zoomable treemap of any folder. Colours show the category; bigger blocks use more space.'
    },
    memory: {
      src: 'assets/screenshot-memory.jpg',
      alt: 'Imposter Memory view with memory pressure, breakdown, usage history and top processes',
      title: 'Imposter — Memory (RAM)',
      badge: 'Live · 2s refresh',
      caption: 'App, wired, compressed and cached memory, pressure, swap and the processes using the most.'
    }
  };

  const tabs = document.querySelectorAll('.showcase-tab');
  const image = document.getElementById('showcase-image');
  const title = document.getElementById('showcase-title');
  const caption = document.getElementById('showcase-caption-text');
  const badge = document.getElementById('showcase-badge');

  // Warm the cache so switching tabs is instant
  Object.values(screenshots).forEach(s => { const i = new Image(); i.src = s.src; });

  tabs.forEach(tab => {
    tab.addEventListener('click', () => {
      tabs.forEach(t => {
        t.classList.remove('active');
        t.setAttribute('aria-selected', 'false');
      });
      tab.classList.add('active');
      tab.setAttribute('aria-selected', 'true');

      const data = screenshots[tab.dataset.target];
      if (!data || !image) return;
      image.style.opacity = '0';
      setTimeout(() => {
        image.src = data.src;
        image.alt = data.alt;
        if (title) title.textContent = data.title;
        if (caption) caption.textContent = data.caption;
        if (badge) badge.textContent = data.badge;
        image.style.opacity = '1';
      }, reduceMotion ? 0 : 150);
    });
  });

  // 4. Copy install command
  document.querySelectorAll('.copy-btn').forEach(btn => {
    btn.addEventListener('click', async () => {
      const text = document.getElementById(btn.dataset.copy)?.textContent?.trim();
      if (!text) return;
      try {
        await navigator.clipboard.writeText(text);
        btn.textContent = 'Copied';
        btn.classList.add('copied');
      } catch {
        btn.textContent = 'Press ⌘C';
      }
      setTimeout(() => {
        btn.textContent = 'Copy';
        btn.classList.remove('copied');
      }, 1800);
    });
  });

  if (reduceMotion) return;

  // 5. 3D tilt on the showcase window
  document.querySelectorAll('.tilt-card, .showcase-window').forEach(card => {
    card.addEventListener('mousemove', e => {
      const r = card.getBoundingClientRect();
      const rx = ((e.clientY - r.top - r.height / 2) / (r.height / 2)) * -2;
      const ry = ((e.clientX - r.left - r.width / 2) / (r.width / 2)) * 2;
      card.style.transform = `perspective(1400px) rotateX(${rx}deg) rotateY(${ry}deg) scale3d(1.005, 1.005, 1.005)`;
    });
    card.addEventListener('mouseleave', () => {
      card.style.transform = 'perspective(1400px) rotateX(0deg) rotateY(0deg) scale3d(1, 1, 1)';
    });
  });

  // 6. Ambient glow that follows the pointer
  const glow = document.createElement('div');
  Object.assign(glow.style, {
    position: 'fixed', width: '400px', height: '400px', borderRadius: '50%',
    background: 'radial-gradient(circle, rgba(83, 142, 151, 0.07) 0%, transparent 70%)',
    pointerEvents: 'none', zIndex: '0', filter: 'blur(60px)',
    transform: 'translate(-50%, -50%)', opacity: '0', transition: 'opacity 0.3s ease'
  });
  document.body.appendChild(glow);
  window.addEventListener('mousemove', e => {
    glow.style.opacity = '1';
    glow.style.left = `${e.clientX}px`;
    glow.style.top = `${e.clientY}px`;
  }, { passive: true });
});
