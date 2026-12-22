### Changes

- When `tehas update --pending`, the follow-ups step of `industry factory create` and of an upgrade's install, ends 78, the command stops with the factory's line and says it is a refusal to fix first, such as a mint the adapter host refused; when it ends 75, it says to run the command again once the adapter host answers, and that a factory before tehas 2.2.1 ends 75 for a refused mint too. This pairs with tehas 2.2.1, whose `tehas update --pending` ends 78 for a refused mint (tehas-app/tehas-factory#5725).
