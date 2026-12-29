### Changes

- The contract says what a press on a page's route is answered that does not say whose page it is from: 400, and nothing is done. It is so since 2.3.0; the contract said until now that such a press is taken as before. One that names another person than the one signed in is 409, as before.

### Adopter action

- This concerns you only if a program of yours presses on the pages' routes with a person's session. Let it send the header `x-industry-login` with the login of that person. Without it each press is answered 400, `This press does not say whose page it is from, so nothing was posted. Load the page again.`
