import '@testing-library/jest-dom/vitest'
import { afterEach } from 'vitest'
import { cleanup } from '@testing-library/react'

// jsdom has no scrolling; the router scrolls to the top on each page.
window.scrollTo = () => {}

afterEach(() => {
  cleanup()
  localStorage.clear()
})
