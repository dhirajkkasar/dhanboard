// Dark colours before the first paint, so the page never flashes white. A file rather than
// inline script, so the page's security policy can refuse every inline script.
try {
  if (localStorage.getItem('darkMode') === 'true') document.documentElement.classList.add('dark')
} catch {
  // Storage turned off: light colours.
}
