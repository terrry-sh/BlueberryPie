# Feature: Nonproductive recursive aliases
# Direct mutual recursion has no finite leaf or constructor guard.
# expect: AP2001 AP2001
type Left = Right
type Right = Left
