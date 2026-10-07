"""Discover actual file locations in the 2wiki and musique GitHub repos."""
import httpx
import json
import re

# 2WikiMultihopQA: explore the repo's tree
def get_tree(owner, repo, path=""):
    r = httpx.get(f"https://api.github.com/repos/{owner}/{repo}/contents/{path}", timeout=15, follow_redirects=True)
    return r.json() if r.status_code == 200 else None

print("=== 2WikiMultihopQA ===")
r = get_tree("Alab-NII", "2wikimultihop", "data")
if isinstance(r, list):
    for entry in r:
        print(f"  {entry['name']:40s} {entry['type']:8s} {entry.get('size', '?')}")
    # peek inside
    sub = next((e for e in r if e['type'] == 'dir'), None)
    if sub:
        r2 = get_tree("Alab-NII", "2wikimultihop", sub['path'])
        for entry in (r2 or []):
            print(f"  {sub['path']}/{entry['name']:30s} {entry['type']:8s} {entry.get('size', '?')}")

print("\n=== MuSiQue ===")
r = get_tree("StonyBrookNLP", "musique", "")
if isinstance(r, list):
    for entry in r:
        print(f"  {entry['name']:40s} {entry['type']:8s} {entry.get('size', '?')}")
# try sub
r2 = get_tree("StonyBrookNLP", "musique", "data")
if isinstance(r2, list):
    for entry in r2:
        print(f"  data/{entry['name']:40s} {entry['type']:8s} {entry.get('size', '?')}")

print("\n=== HotpotQA HF dataset (alt) ===")
r = httpx.get("https://huggingface.co/api/datasets/hotpot_qa", timeout=15, follow_redirects=True)
print(f"  status: {r.status_code}")
if r.status_code == 200:
    data = r.json()
    print(f"  tags: {data.get('tags', [])[:5]}")
    print(f"  siblings (first 10): {[s['rfilename'] for s in data.get('siblings', [])][:10]}")

print("\n=== BLUR search ===")
r = httpx.get("https://api.github.com/search/repositories?q=BLUR+benchmark+tip+of+tongue", timeout=15, follow_redirects=True)
if r.status_code == 200:
    data = r.json()
    for item in data.get('items', [])[:5]:
        print(f"  {item['full_name']:50s} {item.get('description', '')[:60]}")
