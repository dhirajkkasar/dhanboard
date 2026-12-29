import '@testing-library/jest-dom/vitest'
import { afterEach } from 'vitest'
import { cleanup, configure } from '@testing-library/react'

// jsdom has no scrolling; the router scrolls to the top on each page.
window.scrollTo = () => {}

afterEach(() => {
  cleanup()
  localStorage.clear()
})

// On a busy computer a screen can take longer than the usual second to load.
configure({ asyncUtilTimeout: 4000 })
