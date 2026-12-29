// Which statement to download for each kind of investment. Only what an importer reads is
// listed; the steps follow each provider's own pages (checked in December 2026).
interface Statement { own: string; get: string; how: string; site?: [name: string, address: string] }

const STATEMENTS: Statement[] = [
  {
    own: 'Mutual funds, any fund house', get: 'CAMS + KFintech consolidated statement (PDF)',
    how: 'One file has all your funds. Choose “Detailed” and “With zero balance folios”, and start before your first investment if it asks for dates. You make up its password; it comes by email.',
    site: ['CAMS', 'https://www.camsonline.com/Investors/Statements/Consolidated-Account-Statement'],
  },
  {
    own: 'Indian shares and ETFs, on Zerodha', get: 'Tradebook (CSV), one for each financial year',
    how: 'In Console: Reports, then Tradebook, for Equity. One file covers up to 365 days, so repeat it for each year since you began.',
    site: ['Zerodha Console', 'https://console.zerodha.com/reports/tradebook'],
  },
  {
    own: 'NPS', get: 'Transaction statement (PDF or CSV), one for each financial year',
    how: 'From Protean, for Tier I, and for Tier II if you have it.',
    site: ['Protean CRA', 'https://cra.nps-proteantech.in/CRA/'],
  },
  {
    own: 'EPF', get: 'Member passbook (PDF), for every year', how: 'Sign in with your UAN. If you changed jobs, download it for each member ID.',
    site: ['EPFO passbook', 'https://passbook.epfindia.gov.in/MemberPassBook/login'],
  },
  { own: 'PPF, at SBI', get: 'PPF account statement (CSV)', how: 'From SBI net banking, from the day the account was opened.' },
  { own: 'Fixed deposits, at HDFC Bank, ICICI Bank or SBI', get: 'Deposit advice (PDF), one for each deposit', how: 'The bank emails it when a deposit is opened or renewed. Net banking has it too.' },
  {
    own: 'US shares, on Interactive Brokers', get: 'Activity Flex Query (CSV)',
    how: 'In Performance & Reports, then Flex Queries: make an Activity Flex Query with all fields of the Trades section, and run it for each year.',
    site: ['Interactive Brokers', 'https://www.interactivebrokers.com/sso/Login'],
  },
  { own: 'US shares, on Fidelity (RSUs, ESPP)', get: 'Open lots and closed lots (two CSV files for each share)', how: 'Add and save the open lots first. You are asked for the share’s symbol.' },
]

export function WhatToBring() {
  return (
    <>
      <ul aria-label="Statements to download" className="max-w-3xl">
        {STATEMENTS.map((s) => (
          <li key={s.own} className="border-t border-border py-4 sm:grid sm:grid-cols-[13rem_1fr] sm:gap-6">
            <p className="font-medium">{s.own}</p>
            <div>
              <p>{s.get}</p>
              <p className="text-sm text-secondary">
                {s.how}{s.site && <> <a className="lnk" href={s.site[1]} target="_blank" rel="noreferrer">Open {s.site[0]}</a></>}
              </p>
            </div>
          </li>
        ))}
      </ul>
      <p className="mt-2 max-w-3xl border-t border-border pt-4 text-sm text-secondary">
        Not read from a file yet: property, physical gold, sovereign gold bonds, recurring deposits, and other banks and brokers. Your
        monthly CDSL or NSDL demat statement is not needed here: it lists what you hold, not what you paid.
      </p>
    </>
  )
}
