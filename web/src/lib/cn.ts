import { clsx, type ClassValue } from 'clsx'
import { twMerge } from 'tailwind-merge'

/** Class names joined, the later Tailwind class winning over an earlier one it conflicts with. */
export const cn = (...inputs: ClassValue[]): string => twMerge(clsx(inputs))
