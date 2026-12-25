'use client'
import { api } from '@/lib/api'
import { Asset, FDDetail, HoldingRow, ReturnResult } from '@/types'
import { useQuery } from '@/hooks/useQuery'

export interface AssetDetail {
  asset: Asset
  holding: HoldingRow | null      // the same row, and so the same figures, as on the Holdings page
  returns: ReturnResult | null    // units, prices and the pension share
  deposit: FDDetail | null
}

export function useAssetDetail(id: number | null) {
  return useQuery<AssetDetail | null>(async () => {
    const asset = await api.assets.get(id!)
    const isDeposit = asset.asset_type === 'FD' || asset.asset_type === 'RD'
    const [holdings, returns, deposit] = await Promise.all([
      api.returns.holdings([asset.asset_type]),
      api.returns.asset(asset.id).catch(() => null),
      isDeposit ? api.fdDetail.get(asset.id).catch(() => null) : null,
    ])
    return { asset, holding: holdings.holdings.find((h) => h.asset_id === asset.id) ?? null, returns, deposit }
  }, null, String(id), id !== null)
}
