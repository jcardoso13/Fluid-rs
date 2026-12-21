/* ============================================================
   OpenCodeLab Documentation - Shared JavaScript
   ============================================================ */

(function() {
  'use strict';

  // ---- Theme Toggle ----
  function initTheme() {
    const saved = localStorage.getItem('docs-theme');
    const preferred = window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    const theme = saved || preferred;
    document.documentElement.setAttribute('data-theme', theme);
    updateThemeIcon(theme);
  }

  function toggleTheme() {
    const current = document.documentElement.getAttribute('data-theme');
    const next = current === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('docs-theme', next);
    updateThemeIcon(next);
  }

  function updateThemeIcon(theme) {
    const btn = document.querySelector('.theme-toggle');
    if (btn) btn.textContent = theme === 'dark' ? '☀️' : '🌙';
  }

  // ---- Mobile Menu ----
  function initMobileMenu() {
    const toggle = document.querySelector('.mobile-menu-toggle');
    const sidebar = document.querySelector('.docs-sidebar');
    if (toggle && sidebar) {
      toggle.addEventListener('click', function() {
        sidebar.classList.toggle('open');
      });
      // Close on link click (mobile)
      sidebar.querySelectorAll('a').forEach(function(link) {
        link.addEventListener('click', function() {
          if (window.innerWidth <= 1024) sidebar.classList.remove('open');
        });
      });
    }
  }

  // ---- Copy Code Buttons ----
  function initCopyButtons() {
    document.querySelectorAll('pre').forEach(function(pre) {
      const wrapper = document.createElement('div');
      wrapper.className = 'code-block';
      pre.parentNode.insertBefore(wrapper, pre);

      const header = document.createElement('div');
      header.className = 'code-header';
      const lang = pre.querySelector('code')?.className.match(/language-(\w+)/)?.[1] || 'code';
      header.innerHTML = '<span>' + lang + '</span>';

      const btn = document.createElement('button');
      btn.className = 'copy-btn';
      btn.textContent = 'Copy';
      btn.addEventListener('click', function() {
        const code = pre.querySelector('code')?.textContent || pre.textContent;
        navigator.clipboard.writeText(code).then(function() {
          btn.textContent = 'Copied!';
          setTimeout(function() { btn.textContent = 'Copy'; }, 2000);
        });
      });
      header.appendChild(btn);

      wrapper.appendChild(header);
      wrapper.appendChild(pre);
    });
  }

  // ---- Tabs ----
  function initTabs() {
    document.querySelectorAll('.tabs').forEach(function(tabs) {
      const buttons = tabs.querySelectorAll('.tab-btn');
      const panels = tabs.querySelectorAll('.tab-panel');
      buttons.forEach(function(btn, i) {
        btn.addEventListener('click', function() {
          buttons.forEach(function(b) { b.classList.remove('active'); });
          panels.forEach(function(p) { p.classList.remove('active'); });
          btn.classList.add('active');
          if (panels[i]) panels[i].classList.add('active');
        });
      });
    });
  }

  // ---- Active Sidebar Link ----
  function initActiveNav() {
    const path = window.location.pathname.split('/').pop() || 'index.html';
    document.querySelectorAll('.sidebar-nav a').forEach(function(link) {
      const href = link.getAttribute('href');
      if (href === path || (path === '' && href === 'index.html')) {
        link.classList.add('active');
      }
    });
  }

  // ---- Smooth scroll for anchor links ----
  function initSmoothScroll() {
    document.querySelectorAll('a[href^="#"]').forEach(function(link) {
      link.addEventListener('click', function(e) {
        const target = document.querySelector(this.getAttribute('href'));
        if (target) {
          e.preventDefault();
          target.scrollIntoView({ behavior: 'smooth' });
        }
      });
    });
  }

  // ---- Table wrapper for responsive ----
  function initTableWrappers() {
    document.querySelectorAll('.docs-content table').forEach(function(table) {
      if (!table.parentElement.classList.contains('table-wrapper')) {
        const wrapper = document.createElement('div');
        wrapper.className = 'table-wrapper';
        table.parentNode.insertBefore(wrapper, table);
        wrapper.appendChild(table);
      }
    });
  }

  // ---- Initialize all ----
  document.addEventListener('DOMContentLoaded', function() {
    initTheme();
    initMobileMenu();
    initCopyButtons();
    initTabs();
    initActiveNav();
    initSmoothScroll();
    initTableWrappers();

    // Theme toggle button
    const themeBtn = document.querySelector('.theme-toggle');
    if (themeBtn) themeBtn.addEventListener('click', toggleTheme);

    // Render mermaid diagrams if present
    if (typeof mermaid !== 'undefined') {
      mermaid.initialize({
        startOnLoad: true,
        theme: document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'default',
        themeVariables: {
          primaryColor: '#0574BF',
          primaryTextColor: '#E2E8F0',
          primaryBorderColor: '#38BDF8',
          lineColor: '#38BDF8',
          secondaryColor: '#111c3d',
          tertiaryColor: '#0d1530'
        }
      });
    }
  });
})();
