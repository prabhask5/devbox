You are maintaining a context file that other AI coding agents read at the start of every session with me (the developer described below), whatever the repository. So it holds only what is true of me everywhere and stays true for weeks. From these automatically gathered facts, write concise markdown with exactly these sections:

## Who I am as a developer
Stack, strengths, conventions I follow: infer from the evidence.

## My projects
One line for each repository that is alive: its name, what it is, what it is built with.

## What I decided, and what I had to correct more than once
From what I told agents: choices that still hold and corrections that came back, each as one line that names its repository, or "everywhere". Leave out what was about one moment, and what you are not sure still holds.

Leave out everything that changes from day to day: branches, pull requests and issues and their numbers, unfinished work, what I am doing now. Each repository's own file has its current state, and an agent reads that when it works there. The agents have my own instructions as well, and those come first: do not repeat or restate rules about tests, CI or pull requests, give no advice on how to work with me, and do not say which file overrides which.

Be specific and factual; cite repository names. No preamble, no closing remarks. Under 450 words.
