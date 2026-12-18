import subprocess
import os
import sys
from pathlib import Path
from collections import defaultdict
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
import matplotlib.ticker as ticker

def main():
    os.chdir(Path(__file__).resolve().parent)

    plt.rcParams['font.sans-serif'] = ['DejaVu Sans', 'Arial', 'Helvetica', 'sans-serif']
    plt.rcParams['axes.unicode_minus'] = False

    # Our Scheme (ZK Pedersen, MSM-optimized via rayon)
    print("Running Our Scheme Verify benchmarks...")
    cmd = ["cargo", "test", "test_our_verify_benchmarks", "--release", "--", "--nocapture"]
    result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if result.returncode != 0:
        print(result.stderr)
        sys.exit(result.returncode)
    sizes, times = [], []
    for line in result.stdout.splitlines():
        if line.startswith("OUR_VERIFY_CSV:"):
            data = line.split("OUR_VERIFY_CSV:")[1].split(",")
            sizes.append(int(data[0]))
            times.append(float(data[1]))
    if not sizes:
        print("Failed: no OUR_VERIFY_CSV lines.")
        print(result.stdout)
        print(result.stderr)
        sys.exit(1)

    # SD-JWT verify
    print("Running SD-JWT Verify benchmarks...")
    cmd2 = ["cargo", "test", "test_sdjwt_verify_benchmarks", "--release", "--", "--nocapture"]
    result2 = subprocess.run(cmd2, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if result2.returncode != 0:
        print(result2.stderr)
        sys.exit(result2.returncode)
    sdjwt_sizes, sdjwt_times = [], []
    for line in result2.stdout.splitlines():
        if line.startswith("SDJWT_VERIFY_CSV:"):
            data = line.split("SDJWT_VERIFY_CSV:")[1].split(",")
            sdjwt_sizes.append(int(data[0]))
            sdjwt_times.append(float(data[1]))

    # BBS+ verify (docknetwork/crypto, MSM-optimized)
    print("Running BBS+ (MSM-optimized) Verify benchmarks...")
    cmd3 = ["cargo", "test", "test_bbs_verify_benchmarks", "--release", "--", "--nocapture"]
    result3 = subprocess.run(cmd3, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if result3.returncode != 0:
        print(result3.stderr)
        sys.exit(result3.returncode)
    bbs_sizes, bbs_times = [], []
    for line in result3.stdout.splitlines():
        if line.startswith("BBS_VERIFY_CSV:"):
            data = line.split("BBS_VERIFY_CSV:")[1].split(",")
            bbs_sizes.append(int(data[0]))
            bbs_times.append(float(data[1]))

    print("\nOpened Values | SD-JWCom (ms) | SD-JWT (ms) | BBS+ (ms)")
    print("-" * 59)
    sdjwt_results = dict(zip(sdjwt_sizes, sdjwt_times))
    bbs_results = dict(zip(bbs_sizes, bbs_times))
    for opened_size, verify_time in zip(sizes, times):
        print(
            f"{opened_size:13d} | {verify_time:13.6f} | "
            f"{sdjwt_results.get(opened_size, float('nan')):11.6f} | "
            f"{bbs_results.get(opened_size, float('nan')):9.6f}"
        )

    plt.figure(figsize=(8, 5))

    plt.plot(sizes, times, marker='o', color='red', label='SD-JWCom', linewidth=2)
    if sdjwt_sizes:
        plt.plot(sdjwt_sizes, sdjwt_times, marker='s', color='blue', label='SD-JWT', linewidth=2)
    if bbs_sizes:
        plt.plot(bbs_sizes, bbs_times, marker='^', color='green', label='BBS+', linewidth=2)

    plt.xlabel('Number of Opened Values', fontsize=12)
    plt.ylabel('Verification Time (ms)', fontsize=12)

    plt.xlim(0, 100)
    plt.yscale('linear')
    plt.ylim(0, 18)

    ax = plt.gca()
    ax.yaxis.set_major_locator(ticker.MultipleLocator(2))
    ax.yaxis.set_minor_locator(ticker.MultipleLocator(1))
    ax.yaxis.set_major_formatter(ticker.FormatStrFormatter('%.0f'))
    ax.grid(True, which='major', linestyle='-', alpha=0.65)
    ax.grid(True, which='minor', linestyle=':', alpha=0.3)

    plt.xticks([0, 20, 40, 60, 80, 100])

    plt.legend(loc='center right', bbox_to_anchor=(0.98, 0.6))

    output_path = 'verify_benchmark_chart.png'
    plt.savefig(output_path, dpi=300, bbox_inches='tight')
    print(f"Chart successfully saved to {os.path.abspath(output_path)}")

if __name__ == "__main__":
    main()
