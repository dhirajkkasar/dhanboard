#!/bin/sh
# Made-up loan cards on the demo server, to show what each open loan owes now.
set -e
post() { curl -sf -X POST -H 'Content-Type: application/json' -d "$1" http://127.0.0.1:8010/api/family-info > /dev/null; }
post '{"category":"LOAN","label":"Home Loan","member_id":1,"fields":{"Lender":"Made-up Bank","Amount":"40,00,000","Balance Owed":"32,00,000","Balance As Of":"01/04/2026","Interest Rate":"8.5","EMI":"35,000"},"notes":null}'
post '{"category":"LOAN","label":"Car Loan","member_id":1,"fields":{"Lender":"Sample Finance","Balance Owed":"3,00,000","Balance As Of":"01/06/2026"},"notes":null}'
post '{"category":"LOAN","label":"Education Loan","member_id":1,"fields":{"Lender":"Made-up Bank","Status":"Closed"},"notes":null}'
curl -sf http://127.0.0.1:8010/api/loans
