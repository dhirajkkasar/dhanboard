import { QueryClient } from '@tanstack/react-query'
import { ApiError } from '@/api/client'

/** Calls the server refused are not tried again; a lost connection is, twice. */
export const shouldRetry = (failures: number, error: unknown): boolean =>
  failures < 2 && !(error instanceof ApiError && error.status !== null && error.status < 500)

export function makeQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: shouldRetry, staleTime: 30_000, refetchOnWindowFocus: false },
      mutations: { retry: false },
    },
  })
}
