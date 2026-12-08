text: str = "aé🦊"
print(len(""), len(text))
print(text[:1], text[-1:], text[1:])
print(text[99:] == "", text[:-99] == "")
print("a\nb" == "a" + "\n" + "b")
