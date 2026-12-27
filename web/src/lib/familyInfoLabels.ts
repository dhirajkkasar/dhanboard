import type { FamilyCardCategory } from '@/api/types'

interface CardKind {
  label: string
  names: readonly string[]    // offered while naming a card
  fields: readonly string[]   // offered when adding one, and shown as "to add" while editing
}

export const CARD_KINDS: Record<FamilyCardCategory, CardKind> = {
  IDENTITY: { label: 'Personal details', names: ['Personal Details'],
    fields: ['PAN', 'Date of Birth', 'Mobile Numbers', 'Email', 'Passport No.', 'Passport Expiry', 'Blood Group'] },
  EMPLOYER: { label: 'Employment', names: ['Employment Details'],
    fields: ['Employer', 'Employee ID', 'Work Email', 'UAN', 'EPF No.', 'HR Contact'] },
  BANK: { label: 'Bank account', names: [],
    fields: ['Account No.', 'Type', 'IFSC', 'Branch', 'Customer ID', 'Registered Mobile', 'Nominee'] },
  CARD: { label: 'Credit or debit card', names: [],
    fields: ['Issuer', 'Last 4 Digits', 'Type', 'Bill Paid From', 'Bill Date'] },
  ACCOUNT: { label: 'Investment account', names: ['Demat account', 'NPS', 'EPF', 'PPF', 'Physical gold'],
    fields: ['Type', 'Account No.', 'Holds', 'Login ID', 'Registered Email', 'Nominee'] },
  MF_FOLIO: { label: 'Mutual fund folio', names: [],
    fields: ['AMC', 'Folio No.', 'Bought Through', 'Nominee'] },
  INSURANCE: { label: 'Insurance policy', names: ['Term Life', 'Health', 'Employer Life Cover', 'Employer Health Cover', 'Vehicle', 'Home'],
    fields: ['Insurer', 'Policy No.', 'Type', 'Insured', 'Sum Assured', 'Annual Premium', 'Started On', 'Due Date', 'Nominee', 'Helpline'] },
  LOAN: { label: 'Loan', names: ['Home Loan', 'Car Loan', 'Personal Loan'],
    fields: ['Lender', 'Loan No.', 'Amount', 'Interest Rate', 'EMI', 'Balance Owed', 'Balance As Of', 'Paid From', 'Ends On', 'Status'] },
  PROPERTY: { label: 'Property', names: [],
    fields: ['Address', 'Owners', 'Date Acquired', 'Cost', 'Share', 'Registration No.', 'Society Contact', 'Papers Kept In'] },
  VEHICLE: { label: 'Vehicle', names: ['Car', 'Scooter', 'Motorcycle'],
    fields: ['Registration No.', 'Owner', 'Bought On', 'Cost', 'PUC Due', 'Papers Kept In'] },
  UTILITY: { label: 'Utility or bill', names: ['Electricity', 'Gas', 'Water', 'Internet', 'Mobile', 'DTH / Cable TV', 'Property Tax', 'Society Maintenance', 'Streaming'],
    fields: ['Provider', 'Account No.', 'Registered Mobile', 'Paid From', 'Bill Due'] },
  CONTACT: { label: 'Contact', names: ['Chartered Accountant', 'Insurance Agent', 'Bank Contact', 'Family Doctor', 'Lawyer'],
    fields: ['Name', 'Phone', 'Email', 'Helps With'] },
  DOCUMENT: { label: 'Document or where it is kept', names: ['DigiLocker', 'Document Folder', 'Will', 'Bank Locker'],
    fields: ['Holds', 'Kept In', 'Sign In With'] },
  LINK: { label: 'Link', names: [], fields: ['Link', 'What It Is For'] },
  OTHER: { label: 'Other', names: [], fields: [] },
}

export const FAMILY_SECTIONS: readonly { title: string; categories: readonly FamilyCardCategory[] }[] = [
  { title: 'People', categories: ['IDENTITY', 'EMPLOYER'] },
  { title: 'Bank and cards', categories: ['BANK', 'CARD'] },
  { title: 'Investments', categories: ['ACCOUNT', 'MF_FOLIO'] },
  { title: 'Insurance', categories: ['INSURANCE'] },
  { title: 'Loans', categories: ['LOAN'] },
  { title: 'Property and vehicles', categories: ['PROPERTY', 'VEHICLE'] },
  { title: 'Home and utilities', categories: ['UTILITY'] },
  { title: 'Contacts', categories: ['CONTACT'] },
  { title: 'Documents and links', categories: ['DOCUMENT', 'LINK'] },
  { title: 'Other', categories: ['OTHER'] },
]
